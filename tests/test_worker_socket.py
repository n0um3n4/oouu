"""Exercise the single-use worker slot with synthetic frames."""

from pathlib import Path
import socket
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import monotonic
import unittest
from unittest.mock import Mock, patch

from scripts import demo


ROOT = Path(__file__).resolve().parents[1]
REQUEST = b'{"schema_version":1,"operation":"sales.preview"}\n'
RESPONSE = b'{"schema_version":1,"result":"sales.preview"}\n'


@unittest.skipUnless(hasattr(socket, "AF_UNIX") and sys.platform != "win32",
                     "requires Unix socket filesystem permissions")
class WorkerSocketTests(unittest.TestCase):
    def test_cli_handles_one_request_on_the_callers_socket(self) -> None:
        source = (ROOT / "examples/sales.fixture.csv").read_bytes()
        expected = RESPONSE + (ROOT / "quality/demo-result.json").read_bytes()
        with TemporaryDirectory() as directory:
            path = Path(directory) / "job.sock"
            command = [sys.executable, str(ROOT / "scripts/demo.py"), "--socket", str(path)]
            with subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as worker:
                try:
                    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as caller:
                        caller.settimeout(3)
                        caller.bind(str(path))
                        caller.listen(1)
                        connection, _ = caller.accept()
                        with connection:
                            connection.settimeout(3)
                            connection.sendall(REQUEST + source)
                            connection.shutdown(socket.SHUT_WR)
                            with connection.makefile("rb") as reply:
                                self.assertEqual(reply.read(len(expected) + 1), expected)
                    stdout, stderr = worker.communicate(timeout=3)
                    self.assertEqual((worker.returncode, stdout, stderr), (0, b"", b""))
                    self.assertTrue(path.exists())
                finally:
                    if worker.poll() is None:
                        worker.kill()

    def test_does_not_open_a_socket_in_a_shared_directory(self) -> None:
        with TemporaryDirectory() as directory:
            parent = Path(directory)
            path = parent / "job.sock"
            parent.chmod(0o750)
            with self.assertRaisesRegex(SystemExit, "private slot directory"):
                demo.run_worker_slot(path)

    def test_times_out_if_the_caller_never_creates_a_socket(self) -> None:
        with TemporaryDirectory() as directory:
            path = Path(directory) / "job.sock"
            with self.assertRaises(TimeoutError):
                demo.run_worker_slot(path, timeout=0.05)
            self.assertFalse(path.exists())

    def test_request_size_and_absolute_deadline(self) -> None:
        connection = Mock(spec=socket.socket)
        connection.recv.side_effect = lambda size: b"x" * size
        with self.assertRaisesRegex(SystemExit, "exceeds frame limit"):
            demo.read_request(connection, monotonic() + 3)
        self.assertEqual(sum(call.args[0] for call in connection.recv.call_args_list),
                         demo.MAX_REQUEST_BYTES + 1)

        connection.reset_mock()
        connection.recv.side_effect = [b"slow"]
        with patch.object(demo, "monotonic", side_effect=[1, 2]):
            with self.assertRaises(TimeoutError):
                demo.read_request(connection, deadline=2)
        connection.settimeout.assert_called_once_with(1)
