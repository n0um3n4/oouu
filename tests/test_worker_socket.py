"""Exercise the single-use worker slot with synthetic frames."""

from pathlib import Path
import socket
import stat
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import monotonic, sleep
import unittest
from unittest.mock import Mock, patch

from scripts import demo


ROOT = Path(__file__).resolve().parents[1]
REQUEST = b'{"schema_version":1,"operation":"sales.preview"}\n'
RESPONSE = b'{"schema_version":1,"result":"sales.preview"}\n'


@unittest.skipUnless(hasattr(socket, "AF_UNIX") and sys.platform != "win32",
                     "requires Unix socket filesystem permissions")
class WorkerSocketTests(unittest.TestCase):
    def test_cli_accepts_one_request_and_removes_the_socket(self) -> None:
        source = (ROOT / "examples/sales.fixture.csv").read_bytes()
        expected = RESPONSE + (ROOT / "quality/demo-result.json").read_bytes()
        with TemporaryDirectory() as directory:
            path = Path(directory) / "job.sock"
            command = [sys.executable, str(ROOT / "scripts/demo.py"), "--socket", str(path)]
            with subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as worker:
                try:
                    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
                        client.settimeout(3)
                        deadline = monotonic() + 3
                        while True:
                            try:
                                client.connect(str(path))
                                break
                            except (FileNotFoundError, ConnectionRefusedError):
                                if monotonic() >= deadline:
                                    raise
                                sleep(0.01)
                        self.assertEqual(stat.S_IMODE(path.stat().st_mode), 0o600)
                        client.sendall(REQUEST + source)
                        client.shutdown(socket.SHUT_WR)
                        with client.makefile("rb") as reply:
                            self.assertEqual(reply.read(len(expected) + 1), expected)
                    stdout, stderr = worker.communicate(timeout=3)
                    self.assertEqual((worker.returncode, stdout, stderr), (0, b"", b""))
                    self.assertFalse(path.exists())
                finally:
                    if worker.poll() is None:
                        worker.kill()

    def test_does_not_replace_an_existing_path_or_use_a_shared_directory(self) -> None:
        with TemporaryDirectory() as directory:
            parent = Path(directory)
            path = parent / "job.sock"
            path.write_bytes(b"existing")
            with self.assertRaises(OSError):
                demo.serve_worker(path)
            self.assertEqual(path.read_bytes(), b"existing")
            parent.chmod(0o750)
            with self.assertRaisesRegex(SystemExit, "private slot directory"):
                demo.serve_worker(path)

    def test_expired_slot_removes_the_socket(self) -> None:
        with TemporaryDirectory() as directory:
            path = Path(directory) / "job.sock"
            with self.assertRaises(TimeoutError):
                demo.serve_worker(path, timeout=0)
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
