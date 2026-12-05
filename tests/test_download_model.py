"""Exercise private model storage with synthetic bytes and no network."""

from errno import EDQUOT, ENOSPC, EROFS
from hashlib import sha256
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from urllib.error import URLError

from scripts import download_model as download
from scripts.cpu_workspace import directory_fd

MODEL = b"GGUF synthetic model bytes"
PIN = download.Artifact("https://huggingface.co/fixture/model", len(MODEL), sha256(MODEL).hexdigest())


def complete_transfer(url, output, offset, size):
    assert (url, size) == (PIN.url, PIN.size_bytes)
    output.seek(offset)
    output.write(MODEL[offset:])


class DownloadModelTests(unittest.TestCase):
    def setUp(self) -> None:
        self.cache = Path(self.enterContext(TemporaryDirectory()))
        with directory_fd(self.cache) as descriptor:
            self.identity = download.cache_identity(descriptor)
        self.final = self.cache / PIN.filename
        self.partial = self.final.with_suffix(".gguf.part")

    def write_private(self, path: Path, content: bytes) -> None:
        path.write_bytes(content)
        path.chmod(0o600)

    def assert_install_failure(self, outcome: download.DownloadExit) -> None:
        with self.assertRaises(download.DownloadError) as failure:
            download.install(self.cache, self.identity, PIN)
        self.assertEqual(failure.exception.outcome, outcome)

    def test_interrupted_transfer_is_resumed_then_reused(self) -> None:
        def interrupt(_url, output, offset, _size):
            self.assertEqual(offset, 0)
            output.write(MODEL[:8])
            raise download.TransferError("fixture disconnect")

        with patch.object(download, "transfer_model", side_effect=interrupt):
            with self.assertRaises(download.TransferError):
                download.install(self.cache, self.identity, PIN)
        self.assertFalse(self.final.exists())
        self.assertEqual(self.partial.read_bytes(), MODEL[:8])

        with patch.object(download, "transfer_model", side_effect=complete_transfer) as transfer:
            download.install(self.cache, self.identity, PIN)
            self.assertEqual(transfer.call_args.args[2:], (8, PIN.size_bytes))
            download.install(self.cache, self.identity, PIN)
            self.assertEqual(transfer.call_count, 1)
        self.assertEqual(self.final.read_bytes(), MODEL)
        self.assertEqual(self.final.stat().st_mode & 0o777, 0o600)
        self.assertFalse(self.partial.exists())

    def test_keeps_the_previous_file_until_a_complete_verified_replacement(self) -> None:
        old = b"x" * (len(MODEL) + 1)
        self.write_private(self.final, old)
        with patch.object(download, "transfer_model") as transfer:
            for invalid in (b"x" * len(MODEL), old):
                self.write_private(self.partial, invalid)
                self.assert_install_failure(download.DownloadExit.INTEGRITY_FAILED)
                self.assertEqual(self.final.read_bytes(), old)
                self.assertFalse(self.partial.exists())
            self.write_private(self.partial, MODEL)
            download.install(self.cache, self.identity, PIN)
            transfer.assert_not_called()
        self.assertEqual(self.final.read_bytes(), MODEL)

    def test_refuses_linked_public_or_nonregular_files(self) -> None:
        self.partial.symlink_to(self.cache / "outside")
        with self.assertRaises(OSError):
            download.install(self.cache, self.identity, PIN)
        self.partial.unlink()
        os.mkfifo(self.partial, 0o600)
        self.assert_install_failure(download.DownloadExit.UNAVAILABLE)
        self.partial.unlink()
        self.write_private(self.partial, MODEL)
        self.partial.chmod(0o644)
        self.assert_install_failure(download.DownloadExit.UNAVAILABLE)
        self.partial.chmod(0o600)
        unrelated = self.cache / "unrelated"
        unrelated.hardlink_to(self.partial)
        self.assert_install_failure(download.DownloadExit.UNAVAILABLE)
        self.assertEqual(unrelated.read_bytes(), MODEL)

    def test_refuses_changed_busy_public_or_full_storage(self) -> None:
        from fcntl import LOCK_EX, flock

        self.cache.chmod(0o755)
        self.assert_install_failure(download.DownloadExit.UNAVAILABLE)
        self.cache.chmod(0o700)
        with self.assertRaises(download.DownloadError) as wrong_directory:
            download.install(self.cache, "1:1", PIN)
        self.assertEqual(wrong_directory.exception.outcome, download.DownloadExit.UNAVAILABLE)
        with directory_fd(self.cache) as descriptor:
            flock(descriptor, LOCK_EX)
            self.assert_install_failure(download.DownloadExit.BUSY)

        self.write_private(self.final, b"too short")
        with patch.object(download, "free_bytes", return_value=0), patch.object(download, "transfer_model") as transfer:
            self.assert_install_failure(download.DownloadExit.STORAGE_FULL)
            transfer.assert_not_called()

    def test_cli_reports_closed_parent_and_expected_exit_codes(self) -> None:
        candidate = "qwen2.5-0.5b-q4-k-m"
        manifest = download.CATALOG / f"{candidate}.json"
        digest = sha256(manifest.read_bytes()).hexdigest()
        command = ["-B", "-m", "scripts.download_model", candidate, digest, str(self.cache), self.identity]
        child = subprocess.run([sys.executable, *command, "0"], check=False, timeout=5)
        self.assertEqual(child.returncode, download.DownloadExit.UNAVAILABLE)
        with patch.object(download, "CATALOG", self.cache), patch.object(download, "install") as install:
            for changed in (b"{}", b" " * (download.MAX_MANIFEST_BYTES + 1)):
                (self.cache / manifest.name).write_bytes(changed)
                with patch.object(sys, "argv", [*command[2:], str(os.getppid())]):
                    self.assertEqual(download.main(), download.DownloadExit.UNAVAILABLE)
            install.assert_not_called()
        for effect, expected in (
            (None, download.DownloadExit.VERIFIED),
            (download.DownloadError(download.DownloadExit.INTEGRITY_FAILED), download.DownloadExit.INTEGRITY_FAILED),
            (URLError("fixture offline"), download.DownloadExit.TRANSFER_FAILED),
            (OSError(ENOSPC, "fixture full"), download.DownloadExit.STORAGE_FULL),
            (OSError(EDQUOT, "fixture quota"), download.DownloadExit.STORAGE_FULL),
            (OSError(EROFS, "fixture read-only"), download.DownloadExit.UNAVAILABLE),
        ):
            with self.subTest(expected=expected), \
                    patch.object(sys, "argv", [*command[2:], str(os.getppid())]), \
                    patch.object(download, "install", side_effect=effect):
                self.assertEqual(download.main(), expected)
