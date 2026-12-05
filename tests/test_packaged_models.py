"""Exercise the packaged downloader without contacting a model publisher."""

from pathlib import Path
import socket
import sys
from tempfile import TemporaryDirectory
from threading import Thread
import unittest
from unittest.mock import patch

from scripts import serve_packaged_models as broker
from scripts.download_model import DownloadExit
from scripts.smoke_local_model import CpuCandidate


class ModelBrokerTests(unittest.TestCase):
    def setUp(self) -> None:
        scratch = TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.cache = Path(scratch.name)
        self.pin = b"a" * 64
        self.name = CpuCandidate.SMALL.value.encode()

    def handle(self, payload: bytes) -> bytes:
        caller, worker = socket.socketpair()
        with caller, worker:
            caller.settimeout(4)
            caller.sendall(payload)
            broker.handle(worker, self.cache)
            worker.shutdown(socket.SHUT_WR)
            with caller.makefile("rb") as reply:
                return reply.read()

    def test_reads_storage_and_only_accepts_pinned_catalog_commands(self) -> None:
        with patch.object(broker, "outcome", return_value=DownloadExit.VERIFIED) as run:
            self.assertRegex(self.handle(b"storage\n"), rb'^\{"available_bytes": \d+\}$')
            for payload in [
                b"https://example.invalid/elsewhere\n", self.name + b"\n",
                self.name + b" " + b"g" * 64 + b"\n", self.name + b" " + self.pin + b"\nextra",
                b"x" * broker.MAX_REQUEST,
            ]:
                self.assertEqual(self.handle(payload), b"14\n")
            run.assert_not_called()
            self.assertEqual(self.handle(self.name + b" " + self.pin + b"\n"), b"0\n")
            self.assertEqual(run.call_args.args[1][9:12],
                             ["scripts.download_model", self.name.decode(), self.pin.decode()])

    def test_refuses_unusable_storage_and_incomplete_request(self) -> None:
        self.cache.chmod(0o755)
        self.assertEqual(self.handle(b"storage\n"), b"14\n")
        caller, worker = socket.socketpair()
        with caller, worker:
            caller.shutdown(socket.SHUT_WR)
            self.assertEqual(broker.request_line(worker), b"")

    def test_reports_worker_outcomes_and_terminates_on_pause_or_deadline(self) -> None:
        caller, worker = socket.socketpair()
        with caller, worker:
            for code, expected in [(0, DownloadExit.VERIFIED), (17, DownloadExit.UNAVAILABLE)]:
                self.assertEqual(broker.outcome(worker, [sys.executable, "-c", f"raise SystemExit({code})"]),
                                 expected)
            delay = [sys.executable, "-c", "import time; time.sleep(99)"]
            with patch.object(broker, "TRANSFER_SECONDS", 0.01):
                self.assertEqual(broker.outcome(worker, delay), DownloadExit.TRANSFER_FAILED)
            caller.close()
            self.assertEqual(broker.outcome(worker, delay), DownloadExit.UNAVAILABLE)

    def test_refuses_a_public_or_occupied_socket_location(self) -> None:
        self.cache.chmod(0o755)
        with self.assertRaisesRegex(SystemExit, "private socket"):
            broker.serve(self.cache, self.cache)
        self.cache.chmod(0o700)
        (self.cache / "models.sock").write_bytes(b"existing file")
        with self.assertRaisesRegex(SystemExit, "already in use"):
            broker.serve(self.cache, self.cache)
        self.assertEqual((self.cache / "models.sock").read_bytes(), b"existing file")

    def test_replaces_a_stale_socket_and_serves_one_connection(self) -> None:
        path = self.cache / "models.sock"
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as stale:
            stale.bind(str(path))
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
            client.settimeout(3)
            expected = socket.socket
            server = expected(socket.AF_UNIX, socket.SOCK_STREAM)
            # An explicit stop after one accept keeps this unit check in the same process.
            with server, patch.object(broker.socket, "socket", return_value=server), patch.object(
                broker, "handle", side_effect=RuntimeError("checked one request")
            ):
                failures = []

                def serve() -> None:
                    try:
                        broker.serve(self.cache, self.cache)
                    except RuntimeError as error:
                        failures.append(str(error))

                worker = Thread(target=serve, daemon=True)
                worker.start()
                for _ in range(100):
                    try:
                        client.connect(str(path))
                        break
                    except (ConnectionRefusedError, FileNotFoundError):
                        worker.join(0.02)
                else:
                    self.fail("the private downloader could not bind its socket")
                worker.join(3)
                self.assertEqual(failures, ["checked one request"])
                self.assertEqual(path.stat().st_mode & 0o777, 0o600)
