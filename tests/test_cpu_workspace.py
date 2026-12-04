"""Exercise CPU stage ownership and recovery without model assets."""

import os
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from scripts import cpu_workspace as stages


class CpuWorkspaceTests(unittest.TestCase):
    def setUp(self) -> None:
        self.parent = Path(self.enterContext(TemporaryDirectory()))
        with stages.cpu_workspace(self.parent) as workspace:
            self.root = workspace.path.parent

    def test_recovery_removes_only_managed_directories_without_live_leases(self) -> None:
        original = self.parent / "original.gguf"
        original.write_bytes(b"synthetic weights")
        abandoned = self.root / ("run-" + "a" * 32)
        abandoned.mkdir(mode=0o700)
        (abandoned / "model.gguf").write_bytes(b"partial copy")
        (abandoned / "source-link").symlink_to(original)
        unrelated = self.root / "unrelated"
        unrelated.mkdir(mode=0o700)
        symlink = self.root / ("run-" + "b" * 32)
        symlink.symlink_to(unrelated, target_is_directory=True)
        shared = self.root / ("run-" + "c" * 32)
        shared.mkdir(mode=0o755)
        shared.chmod(0o755)

        with stages.cpu_workspace(self.parent):
            self.assertFalse(abandoned.exists())
            self.assertEqual(original.read_bytes(), b"synthetic weights")
            self.assertTrue(symlink.is_symlink())
            self.assertTrue(unrelated.is_dir())
            self.assertTrue(shared.is_dir())

    def test_duplicate_descriptor_keeps_a_workspace_live_after_owner_exit(self) -> None:
        with stages.cpu_workspace(self.parent) as owner:
            fd = os.dup(owner.lease_fd)
        try:
            with self.assertRaisesRegex(ValueError, "workspace is closed"):
                _ = owner.lease_fd
            with stages.cpu_workspace(self.parent):
                self.assertTrue(owner.path.is_dir())
        finally:
            os.close(fd)
        with stages.cpu_workspace(self.parent):
            self.assertFalse(owner.path.exists())

    def test_setup_refuses_shared_or_linked_roots(self) -> None:
        self.root.chmod(0o755)
        with self.assertRaisesRegex(ValueError, "must be private"), stages.cpu_workspace(self.parent):
            self.fail("The shared root was accepted")
        self.root.rmdir()
        outside = self.parent / "outside"
        outside.mkdir(mode=0o700)
        self.root.symlink_to(outside, target_is_directory=True)
        with self.assertRaises(OSError), stages.cpu_workspace(self.parent):
            self.fail("The linked root was accepted")

    def test_a_setgid_temp_directory_can_host_private_workspaces(self) -> None:
        self.root.rmdir()
        self.parent.chmod(0o2700)
        with stages.cpu_workspace(self.parent) as workspace:
            self.assertEqual(workspace.path.stat().st_mode & 0o2777, 0o2700)

    def test_explicit_tmpdir_needs_no_writability_probe_before_recovery(self) -> None:
        with (patch.dict(os.environ, {"TMPDIR": str(self.parent)}),
              patch.object(stages, "gettempdir", side_effect=AssertionError("unexpected fallback")),
              stages.cpu_workspace() as workspace):
            self.assertEqual(workspace.path.parent, self.root)
        self.assertFalse(workspace.path.exists())

    def test_teardown_handles_a_directory_already_removed_by_recovery(self) -> None:
        with stages.cpu_workspace(self.parent) as workspace:
            workspace.path.rmdir()
