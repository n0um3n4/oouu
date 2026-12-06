"""Check offline signing and installation with disposable release keys."""

from contextlib import redirect_stderr, redirect_stdout
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from scripts.check_fixture_container import ROOT
from scripts.package_preview import write_bundle_manifest
from scripts.package_release import NAMESPACE, PAYLOAD, main, package_release, validate_bundle


GITHUB_RELEASES = "https://github.com/n0um3n4/oouu/releases"
CURL = """#!/usr/bin/env python3
import json
from pathlib import Path
import shutil
import sys

args = sys.argv[1:]
with Path("curl-requests.jsonl").open("a", encoding="ascii") as log:
    print(json.dumps(args), file=log)
base = "https://github.com/n0um3n4/oouu/releases"
url = args[-1]
if url == base + "/latest":
    if not Path("latest-url").is_file():
        sys.exit(22)
    sys.stdout.write(Path("latest-url").read_text(encoding="ascii"))
elif url.startswith(base + "/download/"):
    asset = Path("downloads") / url.removeprefix(base + "/download/")
    if not asset.is_file():
        sys.exit(22)
    shutil.copyfile(asset, args[args.index("--output") + 1])
else:
    sys.exit(2)
"""


class SignedReleaseTests(unittest.TestCase):
    def setUp(self) -> None:
        temporary = TemporaryDirectory(prefix="oouu-release-test-")
        self.addCleanup(temporary.cleanup)
        self.folder = Path(temporary.name)
        self.bundle = self.folder / "bundle"
        self.bundle.mkdir()
        for name in PAYLOAD:
            (self.bundle / name).write_text(f"synthetic {name}\n", encoding="ascii")
        self.version = "1.2.3"
        manifest_source = self.folder / "crates" / "api"
        manifest_source.mkdir(parents=True)
        (manifest_source / "Cargo.toml").write_text(f'[package]\nversion = "{self.version}"\n', encoding="ascii")
        write_bundle_manifest(self.bundle, self.folder, {
            name: "sha256:" + str(index) * 64
            for index, name in enumerate(("app", "spreadsheet", "folder", "models"))
        })
        self.key = self.new_key("release-key")
        self.signers = self.folder / "trusted"
        self.signers.write_text("oouu-release " + self.key.with_suffix(".pub").read_text(encoding="ascii"),
                                encoding="ascii")
        self.output = self.folder / "release"
        self.destination = self.folder / "installed with spaces"

    def new_key(self, name: str) -> Path:
        key = self.folder / name
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(key)],
                       timeout=15, check=True, capture_output=True)
        return key

    def prepare(self, key: Path | None = None) -> tuple[Path, Path]:
        version = package_release(self.bundle, self.output, key or self.key)
        archive = self.output / f"oouu-{version}-linux-x86_64.tar.gz"
        return archive, archive.with_suffix(".gz.sig")

    def install(self, archive: Path, signature: Path) -> subprocess.CompletedProcess:
        return subprocess.run([ROOT / "deploy/install-oouu", self.signers, archive, signature, self.destination],
                              timeout=15, check=False, capture_output=True, text=True)

    def serve_release(self, tag: str, archive: Path, signature: Path) -> None:
        files = self.folder / "downloads" / tag
        files.mkdir(parents=True)
        name = f"oouu-{tag.removeprefix('v')}-linux-x86_64.tar.gz"
        shutil.copyfile(archive, files / name)
        shutil.copyfile(signature, files / f"{name}.sig")

    def install_from_github(self, *tag: str) -> subprocess.CompletedProcess:
        curl = self.folder / "curl"
        curl.write_text(CURL, encoding="ascii")
        curl.chmod(0o700)
        return subprocess.run(
            ["bash", ROOT / "deploy/install-oouu", "--github", self.signers, self.destination, *tag],
            cwd=self.folder, env={"PATH": str(self.folder) + os.pathsep + os.defpath},
            timeout=15, check=False, capture_output=True, text=True,
        )

    def requests(self) -> list[list[str]]:
        log = self.folder / "curl-requests.jsonl"
        return [json.loads(line) for line in log.read_text(encoding="ascii").splitlines()] if log.exists() else []

    def test_installs_the_latest_pinned_github_release(self) -> None:
        archive, signature = self.prepare()
        tag = f"v{self.version}"
        self.serve_release(tag, archive, signature)
        (self.folder / "latest-url").write_text(f"{GITHUB_RELEASES}/tag/{tag}", encoding="ascii")

        result = self.install_from_github()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"Installed verified oouu {self.version}", result.stdout)
        self.assertEqual((self.destination / "images.tar").read_bytes(), (self.bundle / "images.tar").read_bytes())
        asset = f"{GITHUB_RELEASES}/download/{tag}/{archive.name}"
        requests = self.requests()
        self.assertEqual([args[-1] for args in requests], [f"{GITHUB_RELEASES}/latest", f"{asset}.sig", asset])
        self.assertIn("--head", requests[0])
        for args in requests:
            self.assertEqual(args[0], "--disable")
            self.assertEqual(args[args.index("--proto") + 1], "=https")
            self.assertEqual(args[args.index("--proto-redir") + 1], "=https")
        self.assertEqual(requests[1][requests[1].index("--max-filesize") + 1], "16384")
        self.assertEqual(requests[2][requests[2].index("--max-filesize") + 1], "2147483648")

        self.assertNotEqual(self.install_from_github().returncode, 0)
        self.assertEqual(self.requests(), requests)
        self.assertFalse(list(self.folder.glob(".oouu-install.*")))

    def test_installs_an_explicit_tag_without_looking_up_latest(self) -> None:
        archive, signature = self.prepare()
        self.serve_release(self.version, archive, signature)
        result = self.install_from_github(self.version)
        self.assertEqual(result.returncode, 0, result.stderr)
        asset = f"{GITHUB_RELEASES}/download/{self.version}/{archive.name}"
        self.assertEqual([args[-1] for args in self.requests()], [f"{asset}.sig", asset])

    def test_rejects_github_release_failures_without_installing(self) -> None:
        unavailable = self.install_from_github()
        self.assertNotEqual(unavailable.returncode, 0)
        self.assertIn("Could not find the latest oouu release", unavailable.stderr)
        (self.folder / "latest-url").write_text("https://example.invalid/tag/v1.2.3", encoding="ascii")
        rejected = self.install_from_github()
        self.assertNotEqual(rejected.returncode, 0)
        self.assertIn("Could not find the latest oouu release", rejected.stderr)
        self.assertEqual([args[-1] for args in self.requests()], [f"{GITHUB_RELEASES}/latest"] * 2)
        for tag in ("../../bundle", "v1.2.3\n1.2.4", "v01.2.3"):
            with self.subTest(tag=tag):
                rejected = self.install_from_github(tag)
                self.assertNotEqual(rejected.returncode, 0)
                self.assertIn("Choose a valid release tag", rejected.stderr)
        self.assertEqual(len(self.requests()), 2)
        self.assertFalse(self.destination.exists())
        self.assertFalse(list(self.folder.glob(".oouu-install.*")))

    def test_rejects_a_missing_tampered_or_mislabeled_github_asset(self) -> None:
        archive, signature = self.prepare()
        tag = "v9.0.0"
        self.serve_release(tag, archive, signature)
        files = self.folder / "downloads" / tag
        asset = files / "oouu-9.0.0-linux-x86_64.tar.gz"
        mislabeled = self.install_from_github(tag)
        self.assertNotEqual(mislabeled.returncode, 0)
        self.assertIn("does not match the GitHub release tag", mislabeled.stderr)
        asset.write_bytes(asset.read_bytes() + b"changed")
        tampered = self.install_from_github(tag)
        self.assertNotEqual(tampered.returncode, 0)
        self.assertIn("signature failed verification", tampered.stderr)
        asset.unlink()
        missing_archive = self.install_from_github(tag)
        self.assertNotEqual(missing_archive.returncode, 0)
        self.assertIn("Could not download the Linux bundle", missing_archive.stderr)
        (files / f"{asset.name}.sig").unlink()
        missing_signature = self.install_from_github(tag)
        self.assertNotEqual(missing_signature.returncode, 0)
        self.assertIn("Could not download the release signature", missing_signature.stderr)
        self.assertFalse(self.destination.exists())
        self.assertFalse(list(self.folder.glob(".oouu-install.*")))

    def test_verifies_and_installs_only_the_signed_files(self) -> None:
        (self.bundle / "local-state").write_text("synthetic state", encoding="ascii")
        archive, signature = self.prepare()
        result = self.install(archive, signature)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("Installed verified oouu", result.stdout)
        self.assertEqual((self.destination / "images.tar").read_bytes(), (self.bundle / "images.tar").read_bytes())
        self.assertFalse((self.destination / "local-state").exists())
        self.assertNotEqual(self.install(archive, signature).returncode, 0)
        self.assertFalse(list(self.folder.glob(".oouu-install.*")))

    def test_refuses_modified_bytes_or_a_foreign_signer(self) -> None:
        archive, signature = self.prepare()
        public = self.signers.read_text(encoding="ascii")
        foreign = self.new_key("foreign-key").with_suffix(".pub").read_text(encoding="ascii")
        self.signers.write_text("oouu-release " + foreign, encoding="ascii")
        self.assertIn("signature failed", self.install(archive, signature).stderr)
        self.signers.write_text(public, encoding="ascii")
        archive.write_bytes(archive.read_bytes() + b"tampered")
        self.assertIn("signature failed", self.install(archive, signature).stderr)
        self.assertFalse(self.destination.exists())
        self.assertFalse(list(self.folder.glob(".oouu-install.*")))

    def test_refuses_manifest_drift_and_symlink_inputs(self) -> None:
        archive = self.bundle / "images.tar"
        archive.write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "checksums"):
            self.prepare()
        archive.unlink()
        archive.symlink_to(self.key)
        with self.assertRaisesRegex(ValueError, "regular bundle file"):
            self.prepare()
        self.assertFalse(self.output.exists())

    def test_checks_release_metadata_and_sizes(self) -> None:
        receipt = self.bundle / "manifest.json"
        original = json.loads(receipt.read_text(encoding="utf-8"))
        for changes, message in (({"platform": "unsupported"}, "metadata"),
                                 ({"images": {}}, "image IDs"),
                                 ({"images": dict.fromkeys(original["images"], "tag")}, "image IDs")):
            with self.subTest(changes=changes):
                receipt.write_text(json.dumps({**original, **changes}), encoding="utf-8")
                with self.assertRaisesRegex(ValueError, message):
                    validate_bundle(self.bundle)
        receipt.write_text(json.dumps(original), encoding="utf-8")
        with patch("scripts.package_release.MAX_BYTES", 1):
            with self.assertRaisesRegex(ValueError, "archive limit"):
                validate_bundle(self.bundle)
        (self.bundle / "VERSION").write_text("incomplete\n", encoding="ascii")
        with self.assertRaisesRegex(ValueError, "invalid release version"):
            validate_bundle(self.bundle)

    def test_cli_publishes_once_and_refuses_overwrite(self) -> None:
        arguments = [str(self.bundle), str(self.output), "--signing-key", str(self.key)]
        with redirect_stdout(io.StringIO()) as printed:
            main(arguments)
        self.assertIn("Signed Linux release", printed.getvalue())
        with redirect_stderr(io.StringIO()) as printed, self.assertRaises(SystemExit) as error:
            main(arguments)
        self.assertEqual(error.exception.code, 1)
        self.assertIn("Choose a new release output directory", printed.getvalue())

    def test_refuses_an_oversized_compressed_archive(self) -> None:
        def write_oversized(_bundle: Path, archive: Path) -> None:
            with archive.open("xb") as large:
                large.truncate(5001)

        with patch("scripts.package_release.MAX_BYTES", 5000), \
                patch("scripts.package_release.archive_bundle", side_effect=write_oversized):
            with self.assertRaisesRegex(ValueError, "archive limit"):
                self.prepare()
        self.assertFalse(self.output.exists())

    def test_refuses_a_traversal_path_even_with_a_valid_signature(self) -> None:
        archive = self.folder / "invalid.tar.gz"
        signature = self.folder / "invalid.sig"
        with tarfile.open(archive, "w:gz") as files:
            entry = tarfile.TarInfo("../outside")
            entry.size = 4
            files.addfile(entry, io.BytesIO(b"test"))
        with archive.open("rb") as data, signature.open("wb") as detached:
            subprocess.run(["ssh-keygen", "-Y", "sign", "-f", str(self.key), "-n", NAMESPACE],
                           stdin=data, stdout=detached, stderr=subprocess.PIPE, timeout=15, check=True)
        self.assertIn("unexpected contents", self.install(archive, signature).stderr)
        self.assertFalse((self.folder / "outside").exists())
