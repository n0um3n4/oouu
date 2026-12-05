"""Exercise the consumer entry point with a local Docker stub."""

from hashlib import file_digest
from hashlib import sha256
import io
import json
from pathlib import Path
import os
import shutil
import subprocess
import tarfile
from tempfile import TemporaryDirectory
from time import monotonic, sleep
import tomllib
import unittest

from scripts.check_fixture_container import ROOT
from scripts.package_preview import exported_image_pins, write_bundle_manifest

DOCKER = """#!/usr/bin/env python3
import os
from pathlib import Path
import sys

args = sys.argv[1:]
files = []
if args[:3] == ["compose", "--env-file", ".env"]:
    args = args[3:]
    while args[:1] == ["-f"]:
        files.append(args[1])
        args = args[2:]
    args.insert(0, "compose")
command = tuple(args[:2])
with Path("commands").open("a", encoding="ascii") as log:
    print(*args, file=log)
if command == ("context", "inspect"):
    print("unix:///var/run/docker.sock")
elif command == ("info", "--format"):
    print(os.environ.get("OOUU_TEST_PLATFORM", "linux x86_64"))
elif command == ("compose", "config"):
    print("oouu-local/app:sha256-" + "1" * 64)
    print("oouu-local/spreadsheet:sha256-" + "2" * 64)
elif command == ("image", "inspect"):
    if not Path("loaded").is_file():
        sys.exit(1)
    print("sha256:" + ("0" * 64 if os.environ.get("OOUU_TEST_MISMATCH") else args[-1].split("-")[-1]))
elif command == ("image", "load"):
    Path("loaded").touch()
elif command == ("compose", "ps"):
    print("healthy")
elif command == ("compose", "up"):
    Path("selection").write_text(os.environ.get("OOUU_WATCH_FOLDER", ""), encoding="utf-8")
    Path("compose-files").write_text(":".join(files), encoding="utf-8")
    Path("image-override").write_text(os.environ.get("OOUU_APP_IMAGE", ""), encoding="utf-8")
else:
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
        (self.folder / ".env").write_text(
            f"OOUU_APP_PINS=sha256:{'1' * 64},sha256:{'3' * 64}\n"
            f"OOUU_SPREADSHEET_PINS=sha256:{'2' * 64},sha256:{'4' * 64}\n",
            encoding="ascii",
        )

    def run_launcher(self, *arguments: str, selection: str | None = None) -> subprocess.CompletedProcess:
        return subprocess.run([str(self.launcher), *arguments], env=self.environment, cwd=self.folder.parent,
                              input=selection, capture_output=True, text=True, timeout=10, check=False)

    def test_loads_the_archive_once_from_the_bundle_and_starts(self) -> None:
        (self.folder / "images.tar").touch()
        for _ in range(2):
            result = self.run_launcher()
            self.assertEqual(result.returncode, 0, result.stderr)
        log = (self.folder / "commands").read_text(encoding="ascii").splitlines()
        self.assertEqual(log.count("image load --input images.tar"), 1)
        self.assertEqual(log.count("compose up"), 2)

    def test_prepares_the_images_without_starting_the_workspace(self) -> None:
        (self.folder / "images.tar").touch()
        result = self.run_launcher("--prepare")
        self.assertEqual(result.returncode, 0, result.stderr)
        commands = (self.folder / "commands").read_text(encoding="ascii")
        self.assertIn("image load --input images.tar", commands)
        self.assertNotIn("compose up", commands)

    def test_explains_a_missing_archive_or_unsupported_engine(self) -> None:
        result = self.run_launcher()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("images.tar", result.stderr)
        self.environment["OOUU_TEST_PLATFORM"] = "linux arm64"
        result = self.run_launcher()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Linux x86-64", result.stderr)

    def test_version_and_archive_verification(self) -> None:
        (self.folder / "VERSION").write_text("1.0.0-rc.1\n", encoding="ascii")
        self.assertEqual(self.run_launcher("--version").stdout.strip(), "1.0.0-rc.1")
        (self.folder / "images.tar").write_bytes(b"synthetic test archive")
        (self.folder / "SHA256SUMS").write_text("0" * 64 + "  images.tar\n", encoding="ascii")
        rejected = self.run_launcher("--no-browser")
        self.assertNotEqual(rejected.returncode, 0)
        self.assertIn("failed verification", rejected.stderr)
        self.assertFalse((self.folder / "loaded").exists())

    def test_records_the_source_version_and_bundle_digests(self) -> None:
        archive = self.folder / "images.tar"
        archive.write_bytes(b"synthetic archive")
        write_bundle_manifest(self.folder, ROOT, {"app": "sha256:" + "1" * 64})
        with (self.folder / "manifest.json").open(encoding="utf-8") as receipt:
            manifest = json.load(receipt)
        with (ROOT / "crates/api/Cargo.toml").open("rb") as source:
            self.assertEqual(manifest["version"], tomllib.load(source)["package"]["version"])
        self.assertEqual(manifest["platform"], "linux-x86_64")
        with archive.open("rb") as payload:
            digest = file_digest(payload, "sha256").hexdigest()
        self.assertEqual(manifest["sha256"]["images.tar"], digest)
        self.assertIn(digest + "  images.tar", (self.folder / "SHA256SUMS").read_text(encoding="ascii"))

    def test_rejects_a_remote_docker_endpoint_before_running_any_command(self) -> None:
        self.environment["DOCKER_HOST"] = "tcp://docker.example.invalid:2375"
        result = self.run_launcher()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("on this computer", result.stderr)
        self.assertFalse((self.folder / "commands").exists())

    def test_selected_folder_uses_the_fixed_read_only_overlay(self) -> None:
        (self.folder / "images.tar").touch()
        chosen = self.folder.parent / "watch this & that"
        chosen.mkdir()
        result = self.run_launcher("--choose-folder", selection=chosen.name + "\n")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.folder / "selection").read_text(encoding="utf-8"), str(chosen))
        self.assertEqual((self.folder / "compose-files").read_text(encoding="utf-8"),
                         "compose.yaml:compose.folder.yaml")
        result = self.run_launcher("--watch-folder", "/")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("dedicated folder", result.stderr)

    def test_only_the_bundled_composition_selects_images(self) -> None:
        (self.folder / "images.tar").touch()
        self.environment["OOUU_APP_IMAGE"] = "unverified:latest"
        result = self.run_launcher("--models")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.folder / "compose-files").read_text(encoding="utf-8"),
                         "compose.yaml:compose.models.yaml")
        self.assertEqual((self.folder / "image-override").read_text(encoding="utf-8"), "")
        self.environment["COMPOSE_FILE"] = "/tmp/unverified.yaml"
        self.assertIn("supplied oouu Compose files", self.run_launcher().stderr)

    def test_refuses_tags_that_resolve_to_the_wrong_image(self) -> None:
        (self.folder / "images.tar").touch()
        self.environment["OOUU_TEST_MISMATCH"] = "1"
        result = self.run_launcher()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("does not match this bundle", result.stderr)
        self.assertNotIn("compose up", (self.folder / "commands").read_text(encoding="ascii"))

    def test_an_export_pins_both_docker_image_identity_formats(self) -> None:
        archive = self.folder / "images.tar"
        config = "sha256:" + "1" * 64
        reference = "oouu-local/app:sha256-" + "1" * 64
        data = json.dumps({"config": {"digest": config}}).encode()
        manifest = "sha256:" + sha256(data).hexdigest()
        descriptor = {"digest": manifest, "annotations": {"io.containerd.image.name": "docker.io/" + reference}}
        with tarfile.open(archive, "w") as store:
            index = json.dumps({"manifests": [descriptor]}).encode()
            for name, payload in (("index.json", index), ("blobs/" + manifest.replace(":", "/"), data)):
                entry = tarfile.TarInfo(name)
                entry.size = len(payload)
                store.addfile(entry, io.BytesIO(payload))

        for builder_digest in (config, manifest):
            self.assertEqual(exported_image_pins(archive, {"app": (reference, builder_digest)}),
                             {"app": (config, manifest)})
        with self.assertRaisesRegex(ValueError, "incorrect pinned image"):
            exported_image_pins(archive, {"app": (reference, "sha256:" + "0" * 64)})

    def test_opens_the_loopback_page_after_service_health(self) -> None:
        (self.folder / "images.tar").touch()
        self.environment["DISPLAY"] = ":test"
        opener = self.folder / "xdg-open"
        opener.write_text('#!/bin/sh\nprintf "%s\\n" "$1" > opened\n', encoding="utf-8")
        opener.chmod(0o700)
        result = self.run_launcher()
        self.assertEqual(result.returncode, 0, result.stderr)
        opened = self.folder / "opened"
        deadline = monotonic() + 5
        while not opened.is_file() and monotonic() < deadline:
            sleep(0.05)
        self.assertEqual(opened.read_text(encoding="utf-8"), "http://127.0.0.1:8787/\n")
        opened.unlink()
        result = self.run_launcher("--no-browser")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse(opened.exists())
