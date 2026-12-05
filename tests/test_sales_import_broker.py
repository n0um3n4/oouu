"""Verify the trusted bridge, bounded frames, and process cleanup."""

from contextlib import nullcontext
from pathlib import Path
import socket
import subprocess
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, patch

from scripts import sales_import_broker as broker
from scripts.import_worker_lease import ImportWorkerLease
from scripts.summarize_local_sales import Format, SalesWorker, SnapshotRejected
from scripts.preview_memory import InsufficientMemory, MemoryAdmissionError


class BrowserImportBrokerTests(unittest.TestCase):
    def setUp(self) -> None:
        self.worker = Mock(spec=SalesWorker)
        self.worker.summarize.return_value = b'{"total":"0.09"}'
        self.root = Path(self.enterContext(TemporaryDirectory()))
        self.lease = Mock(spec=ImportWorkerLease)
        self.lease.lock_fd = 42

    def exchange(self, frame: bytes) -> tuple[bool, bytes]:
        client, server = socket.socketpair()
        with client, server:
            client.settimeout(3)
            client.sendall(frame)
            client.shutdown(socket.SHUT_WR)
            healthy = broker.process_import(server, self.worker)
            server.close()
            with client.makefile("rb") as reply:
                return healthy, reply.read()

    def test_only_fixed_formats_receive_the_selected_snapshot(self) -> None:
        for header, format in [(b"sales.csv.v1\n", Format.CSV), (b"sales.xlsx.v1\n", Format.XLSX)]:
            self.assertEqual(self.exchange(header + b"synthetic"), (True, b'ok\n{"total":"0.09"}'))
            self.worker.summarize.assert_called_with(format, b"synthetic")
        self.worker.summarize.reset_mock()
        for frame in [b"/alternate/path\nunsafe", b"sales.csv.v1\n"]:
            self.assertEqual(self.exchange(frame), (True, b"rejected\n"))
        self.worker.summarize.assert_not_called()

    def test_rejection_releases_the_worker_and_infrastructure_failure_closes_admission(self) -> None:
        self.worker.summarize.side_effect = SnapshotRejected("invalid sheet")
        self.assertEqual(self.exchange(b"sales.xlsx.v1\nworkbook"), (True, b"rejected\n"))
        self.worker.summarize.side_effect = subprocess.TimeoutExpired("synthetic worker", 20)
        self.assertEqual(self.exchange(b"sales.csv.v1\ntable"), (False, b"unavailable\n"))
        broken = Mock(spec=socket.socket)
        broken.sendall.side_effect = BrokenPipeError()
        broker.send_reply(broken, b"unavailable\n")

    def test_low_memory_keeps_admission_open_and_an_unusable_probe_closes_it(self) -> None:
        self.worker.summarize.side_effect = InsufficientMemory("Free memory")
        self.assertEqual(self.exchange(b"sales.csv.v1\ntable"), (True, b"low_memory\n"))
        self.worker.summarize.side_effect = MemoryAdmissionError("Could not measure memory")
        self.assertEqual(self.exchange(b"sales.csv.v1\ntable"), (False, b"unavailable\n"))

    def test_launcher_reaps_the_app_and_closes_a_failed_worker_socket(self) -> None:
        for failure, expected in [(None, b'ok\n{"total":"0.09"}'),
                                  (AssertionError("cleanup failed"), b"unavailable\n")]:
            with self.subTest(failure=failure):
                self.worker.summarize.side_effect = failure
                self.assert_private_socket_launch(expected, retain=failure is None)

    def test_setup_report_uses_the_open_launcher_pipe(self) -> None:
        self.assert_private_socket_launch(b'ok\n{"total":"0.09"}', retain=True, setup_report=b'{}')
        with patch.object(broker, "require_local_docker") as engine, \
                self.assertRaisesRegex(SystemExit, "setup report exceeds 8 KiB"):
            broker.launch_imports(self.root, ["preview"], self.root, setup_report=b" " * 8193)
        engine.assert_not_called()

    def assert_private_socket_launch(self, expected: bytes, *, retain: bool,
                                     setup_report: bytes | None = None) -> None:
        app = Mock(spec=subprocess.Popen)
        app.stdin = Mock()
        app.poll.side_effect = [None, 0, 0]
        app.wait.return_value = 0
        endpoint = None
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
            def start(argv, *, cwd, stdin, pass_fds):
                nonlocal endpoint
                endpoint = argv[2]
                expected_args = ["preview", "--import-socket", endpoint, "--watch-launcher"]
                if retain:
                    expected_args.append("--retain-imports")
                if setup_report is not None:
                    expected_args.append("--setup-report")
                self.assertEqual(argv, expected_args)
                self.assertEqual(cwd, self.root)
                self.assertEqual(stdin, subprocess.PIPE)
                self.assertEqual(pass_fds, (self.lease.lock_fd,))
                self.assertEqual(endpoint.parent.stat().st_mode & 0o777, 0o700)
                self.assertEqual(endpoint.stat().st_mode & 0o777, 0o600)
                client.connect(str(endpoint))
                client.sendall(b"sales.csv.v1\ntable")
                client.shutdown(socket.SHUT_WR)
                return app

            with patch.object(broker, "sales_driver"), patch.object(broker, "require_local_docker"), \
                 patch.object(broker, "open_import_lease", return_value=nullcontext(self.lease)), \
                 patch.object(broker, "prepare_worker", return_value=self.worker), \
                 patch.object(broker.subprocess, "Popen", side_effect=start):
                self.assertEqual(broker.launch_imports(self.root, ["preview"], self.root, retain=retain,
                                                       setup_report=setup_report), 0)
            with client.makefile("rb") as response:
                self.assertEqual(response.read(), expected)
        self.assertFalse(endpoint.parent.exists())
        app.stdin.close.assert_called_once_with()
        if setup_report is None:
            app.stdin.write.assert_not_called()
        else:
            app.stdin.write.assert_called_once_with(len(setup_report).to_bytes(4, "big") + setup_report)
            app.stdin.flush.assert_called_once_with()

    def test_launcher_stops_an_idle_session_and_reaps_a_nonresponsive_app(self) -> None:
        app = Mock(spec=subprocess.Popen)
        app.stdin = Mock()
        with patch.object(broker, "sales_driver"), patch.object(broker, "require_local_docker"), \
             patch.object(broker, "open_import_lease", return_value=nullcontext(self.lease)), \
             patch.object(broker, "prepare_worker", return_value=self.worker), \
             patch.object(broker.subprocess, "Popen", return_value=app):
            app.poll.side_effect = [None, 0, 0]
            app.wait.return_value = 0
            self.assertEqual(broker.launch_imports(self.root, ["preview"], self.root), 0)

            app.poll.side_effect = [0, None]
            app.wait.side_effect = [KeyboardInterrupt, subprocess.TimeoutExpired("preview", 5), 0]
            with self.assertRaises(KeyboardInterrupt):
                broker.launch_imports(self.root, ["preview"], self.root)

            app.poll.side_effect = [1]
            app.wait.side_effect = None
            app.wait.return_value = 1
            app.stdin.flush.side_effect = BrokenPipeError()
            app.stdin.close.side_effect = BrokenPipeError()
            self.assertEqual(broker.launch_imports(self.root, ["preview"], self.root, setup_report=b'{}'), 1)
        self.assertEqual(app.stdin.close.call_count, 3)
        app.kill.assert_called_once()
