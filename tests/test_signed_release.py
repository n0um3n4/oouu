"""Check offline signing and installation with disposable release keys."""

import io
import json
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
import subprocess
import tarfile
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from scripts.check_fixture_container import ROOT
from scripts.package_preview import write_bundle_manifest
from scripts.package_release import NAMESPACE, PAYLOAD, main, package_release, validate_bundle


class SignedReleaseTests(unittest.TestCase):
    def setUp(self) -> None:
        temporary = TemporaryDirectory(prefix="oouu-release-test-")
        self.addCleanup(temporary.cleanup)
        self.folder = Path(temporary.name)
        self.bundle = self.folder / "bundle"
        self.bundle.mkdir()
        for name in PAYLOAD:
            (self.bundle / name).write_text(f"synthetic {name}\n", encoding="ascii")
        write_bundle_manifest(self.bundle, ROOT, {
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
