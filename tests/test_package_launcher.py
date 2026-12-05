"""Exercise the consumer entry point with a local Docker stub."""

from pathlib import Path
import os
import shutil
import subprocess
from tempfile import TemporaryDirectory
import unittest

from scripts.check_fixture_container import ROOT

DOCKER = """#!/usr/bin/env python3
import os
from pathlib import Path
import sys

command = tuple(sys.argv[1:3])
with Path("commands").open("a", encoding="ascii") as log:
    print(*sys.argv[1:], file=log)
if command == ("context", "inspect"):
    print("unix:///var/run/docker.sock")
elif command == ("info", "--format"):
    print(os.environ.get("OOUU_TEST_PLATFORM", "linux x86_64"))
elif command == ("compose", "config"):
    print("sha256:" + "1" * 64)
    print("sha256:" + "2" * 64)
elif command == ("image", "inspect"):
    if not Path("loaded").is_file():
        sys.exit(1)
elif command == ("image", "load"):
    Path("loaded").touch()
elif command != ("compose", "up"):
    sys.exit(2)
"""


class PackageLauncherTests(unittest.TestCase):
    def setUp(self) -> None:
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.folder = Path(directory.name) / "oouu preview"
        self.folder.mkdir()
        self.launcher = self.folder / "start-oouu"
        shutil.copy2(ROOT / "deploy/start-oouu", self.launcher)
        docker = self.folder / "docker"
        docker.write_text(DOCKER, encoding="utf-8")
        docker.chmod(0o700)
        self.environment = {"PATH": str(self.folder) + os.pathsep + os.defpath}

    def run_launcher(self) -> subprocess.CompletedProcess:
        return subprocess.run([str(self.launcher)], env=self.environment, cwd=self.folder.parent,
                              capture_output=True, text=True, timeout=10, check=False)

    def test_loads_the_archive_once_from_the_bundle_and_starts(self) -> None:
        (self.folder / "images.tar").touch()
        for _ in range(2):
            result = self.run_launcher()
            self.assertEqual(result.returncode, 0, result.stderr)
        log = (self.folder / "commands").read_text(encoding="ascii").splitlines()
        self.assertEqual(log.count("image load --input images.tar"), 1)
        self.assertEqual(log.count("compose up"), 2)

    def test_explains_a_missing_archive_or_unsupported_engine(self) -> None:
        result = self.run_launcher()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("images.tar", result.stderr)
        self.environment["OOUU_TEST_PLATFORM"] = "linux arm64"
        result = self.run_launcher()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Linux x86-64", result.stderr)

    def test_rejects_a_remote_docker_endpoint_before_running_any_command(self) -> None:
        self.environment["DOCKER_HOST"] = "tcp://docker.example.invalid:2375"
        result = self.run_launcher()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("on this computer", result.stderr)
        self.assertFalse((self.folder / "commands").exists())
