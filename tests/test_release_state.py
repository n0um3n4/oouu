"""Test the packaged filesystem and Docker boundaries for saved work."""

from pathlib import Path
import io
import os
import subprocess
import tarfile
from tempfile import TemporaryDirectory
import unittest

from scripts.check_fixture_container import ROOT


DOCKER = """#!/usr/bin/env python3
import os
from pathlib import Path
import sys

args = sys.argv[1:]
if args[0] == "compose":
    args = args[9:]
with open(os.environ["TEST_COMMANDS"], "a", encoding="utf-8") as log:
    print(*args, file=log)
if args[:3] == ["context", "inspect", "--format"]:
    print("unix:///var/run/docker.sock")
elif args[:4] == ["ps", "--all", "--quiet", "app"]:
    print("synthetic-container")
elif args[:3] == ["image", "inspect", "--format"]:
    print("pinned-image")
elif args[:5] == ["inspect", "--type", "container", "--format", "{{.State.Status}}"]:
    print(os.environ.get("TEST_STATUS", "exited"))
elif args[:5] == ["inspect", "--type", "container", "--format", "{{.Image}}"]:
    print(os.environ.get("TEST_IMAGE", "pinned-image"))
elif args[:2] == ["volume", "inspect"]:
    sys.exit(1)
elif args[:3] == ["cp", "--archive", "synthetic-container:/state/."]:
    sys.stdout.buffer.write(Path(os.environ["TEST_STATE"]).read_bytes())
elif args[:3] == ["cp", "--archive", "-"]:
    sys.stdin.buffer.read()
    sys.exit(int(os.environ.get("TEST_RESTORE", "0")))
elif args in (["create"], ["down", "--volumes"]):
    pass
else:
    sys.exit(2)
"""


class PackagedStateTests(unittest.TestCase):
    def setUp(self) -> None:
        temporary = TemporaryDirectory(prefix="oouu-state-test-")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.bundle = self.root / "bundle"
        self.bundle.mkdir()
        (self.bundle / ".env").write_text("OOUU_APP_IMAGE=pinned-image\n", encoding="ascii")
        (self.bundle / "compose.yaml").touch()
        self.version = self.bundle / "VERSION"
        self.version.write_text("1.0.0-rc.1\n", encoding="ascii")
        launcher = self.bundle / "start-oouu"
        launcher.write_text('#!/bin/sh\n[ "$1" = --prepare ]\n', encoding="ascii")
        launcher.chmod(0o700)
        docker = self.root / "docker"
        docker.write_text(DOCKER, encoding="utf-8")
        docker.chmod(0o700)
        self.state = self.root / "synthetic.tar"
        with tarfile.open(self.state, "w") as archive:
            entry = tarfile.TarInfo("./runs.sqlite3")
            entry.size = 4
            archive.addfile(entry, io.BytesIO(b"test"))
        self.commands = self.root / "commands"
        self.backup = self.root / "backup folder"
        self.environment = {"PATH": str(self.root) + os.pathsep + os.defpath,
                            "TEST_STATE": str(self.state), "TEST_COMMANDS": str(self.commands)}

    def invoke(self, action: str, **environment: str) -> subprocess.CompletedProcess:
        return subprocess.run([ROOT / "deploy/oouu-state", action, self.bundle, self.backup],
                              env=self.environment | environment, check=False, capture_output=True,
                              text=True, timeout=10)

    def save_backup(self) -> None:
        result = self.invoke("backup")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.backup / "state.tar").read_bytes(), self.state.read_bytes())

    def test_backup_needs_the_stopped_workspace_and_the_matching_release(self) -> None:
        self.assertIn("Stop the workspace", self.invoke("backup", TEST_STATUS="running").stderr)
        self.assertIn("different version", self.invoke("backup", TEST_IMAGE="other-image").stderr)
        self.assertFalse(self.backup.exists())
        self.assertNotIn("cp --archive", self.commands.read_text(encoding="utf-8"))
        self.save_backup()
        self.assertIn("Choose a new backup", self.invoke("backup").stderr)

    def test_restore_and_upgrade_keep_the_original_backup(self) -> None:
        self.save_backup()
        result = self.invoke("restore")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("COMPOSE_PROJECT_NAME=oouu-recovered-", result.stdout)
        self.version.write_text("1.0.0\n", encoding="ascii")
        self.assertIn("same oouu version", self.invoke("restore").stderr)
        result = self.invoke("upgrade")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.backup / "VERSION").read_text(encoding="ascii"), "1.0.0-rc.1\n")
        self.version.write_text("0.9.9\n", encoding="ascii")
        self.assertIn("newer verified release", self.invoke("upgrade").stderr)

    def test_failed_restore_never_activates_and_cleans_its_prepared_workspace(self) -> None:
        self.save_backup()
        failed = self.invoke("restore", TEST_RESTORE="1")
        self.assertNotEqual(failed.returncode, 0)
        self.assertNotIn("Ready to open", failed.stdout)
        self.assertIn("down --volumes", self.commands.read_text(encoding="utf-8"))
        (self.backup / "state.tar").write_bytes(b"damaged")
        self.commands.unlink()
        self.assertIn("checksum failed", self.invoke("restore").stderr)
        self.assertNotIn("create", self.commands.read_text(encoding="utf-8"))
