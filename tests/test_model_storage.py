"""Verify the setup-only model storage capability with temporary paths."""

import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from scripts import model_storage


class ModelStorageTests(unittest.TestCase):
    def setUp(self) -> None:
        self.root = Path(self.enterContext(TemporaryDirectory()))
        self.enterContext(patch.object(model_storage, "machine", return_value="x86_64"))
        self.which = self.enterContext(patch.object(model_storage, "which", return_value="/usr/bin/setpriv"))

    def test_creates_private_default_or_selected_model_storage(self) -> None:
        for selected in (None, self.root / "selected" / "models"):
            with self.subTest(selected=selected), patch.object(Path, "home", return_value=self.root):
                storage = model_storage.prepare_model_storage(self.root, selected)
                destination = selected or self.root / ".local/share/oouu/models"
                self.assertEqual(storage["directory"], str(destination))
                self.assertGreater(storage["available_bytes"], 0)
                info = destination.stat()
                self.assertEqual(info.st_mode & 0o777, 0o700)
                self.assertEqual(storage["tools"], {
                    "source": str(self.root.resolve()),
                    "python": str(Path(sys.executable).resolve()),
                    "setpriv": "/usr/bin/setpriv",
                    "cache_identity": f"{info.st_dev}:{info.st_ino}",
                })
        self.which.assert_called_with("setpriv", path=os.defpath)

    def test_reports_missing_host_support_and_insecure_destinations(self) -> None:
        with patch.object(model_storage, "machine", return_value="aarch64"), \
                self.assertRaisesRegex(SystemExit, "Linux x86-64"):
            model_storage.prepare_model_storage(self.root, self.root / "models")
        self.which.return_value = None
        with self.assertRaisesRegex(SystemExit, "util-linux"):
            model_storage.prepare_model_storage(self.root, self.root / "models")
        self.which.return_value = "/usr/bin/setpriv"
        self.assertEqual(list(self.root.iterdir()), [])
        public = self.root / "public"
        public.mkdir(mode=0o755)
        with self.assertRaisesRegex(SystemExit, "permissions 0700"):
            model_storage.prepare_model_storage(self.root, public)
        link = self.root / "link"
        link.symlink_to(self.root, target_is_directory=True)
        with self.assertRaisesRegex(SystemExit, "writable local model directory"):
            model_storage.prepare_model_storage(self.root, link)

    def test_preflight_refuses_model_storage_option(self) -> None:
        command = [sys.executable, "-B", "-m", "scripts.launch_preview", "--preflight",
                   "--model-directory", str(self.root / "models")]
        result = subprocess.run(command, capture_output=True, text=True, check=False, timeout=5)
        self.assertEqual(result.returncode, 2)
        self.assertIn("--model-directory requires --setup", result.stderr)
        self.assertEqual(list(self.root.iterdir()), [])
