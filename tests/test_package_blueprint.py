"""Check the source inventory and both generated blueprint artifacts."""

from hashlib import sha256
import json
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from zipfile import ZipFile

from scripts.package_blueprint import INVENTORY, ZIP_PREFIX, source_files


ROOT = Path(__file__).resolve().parents[1]


class BlueprintPackagingTests(unittest.TestCase):
    def setUp(self) -> None:
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name).resolve()

    def write_source(self, name: str, body: str) -> None:
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(body, encoding="utf-8")

    def test_missing_duplicate_and_invalid_sources_fail_closed(self) -> None:
        self.write_source("README.md", "approved")
        for contents in (
            "", "README.md\nREADME.md\n", "missing.md\n", "../escape.md\n",
            "/absolute.md\n", "scripts//file.py\n", "docs\\file.md\n",
            "DELIVERY_MANIFEST.json\n",
        ):
            with self.subTest(contents=contents):
                self.write_source(INVENTORY, contents)
                with self.assertRaises(ValueError):
                    source_files(self.root)

    def test_rejects_symlink_inputs_and_inventory(self) -> None:
        self.write_source("real/synthetic.md", "synthetic")
        (self.root / "linked").symlink_to("real", target_is_directory=True)
        (self.root / "alias.md").symlink_to("real/synthetic.md")
        for name in ("linked/synthetic.md", "alias.md"):
            with self.subTest(name=name):
                self.write_source(INVENTORY, name + "\n")
                with self.assertRaises(ValueError):
                    source_files(self.root)
        inventory = self.root / INVENTORY
        inventory.unlink()
        inventory.symlink_to(self.root / "real/synthetic.md")
        with self.assertRaises(ValueError):
            source_files(self.root)

    def test_archive_and_guide_use_only_approved_sources(self) -> None:
        names = (ROOT / INVENTORY).read_text(encoding="utf-8").splitlines()
        for name in names:
            body = "approved"
            if name == "README.md":
                body = ("[Roadmap](docs/ROADMAP.md) "
                        "[License](LICENSE) [Example](https://example.invalid)\n"
                        "![Sales import demo](docs/media/sales-import-demo.gif)\n"
                        "![External image](https://example.invalid/image.png)")
            self.write_source(name, body)
        self.write_source(INVENTORY, "\n".join(names) + "\n")
        script = self.root / "scripts" / "package_blueprint.py"
        shutil.copyfile(ROOT / "scripts" / script.name, script)
        self.write_source("examples/extra.fixture.csv", "unlisted synthetic CSV")
        self.write_source("docs/adrs/extra.md", "unlisted synthetic ADR")

        self.write_source("quality/blueprint-checks.json", '{"status":"failed"}')
        result = subprocess.run([sys.executable, str(script)], capture_output=True, text=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("validate the blueprint before packaging", result.stderr)
        self.assertFalse((self.root / "dist").exists())

        self.write_source("quality/blueprint-checks.json", '{"status":"passed"}')
        result = subprocess.run([sys.executable, str(script)], capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        paths = json.loads(result.stdout)
        archive = Path(paths["zip"])
        with ZipFile(archive) as bundle:
            manifest = ZIP_PREFIX + "DELIVERY_MANIFEST.json"
            self.assertEqual(set(bundle.namelist()), {ZIP_PREFIX + name for name in names} | {manifest})
            self.assertIn(ZIP_PREFIX + "LICENSE", bundle.namelist())
            self.assertIn(b"![Sales import demo](docs/media/sales-import-demo.gif)",
                          bundle.read(ZIP_PREFIX + "README.md"))
            self.assertIsNone(bundle.testzip())
            for entry in json.loads(bundle.read(manifest)):
                data = bundle.read(ZIP_PREFIX + entry["path"])
                self.assertEqual(entry["size_bytes"], len(data))
                self.assertEqual(entry["sha256"], sha256(data).hexdigest())
        guide = Path(paths["guide"]).read_text(encoding="utf-8")
        self.assertNotIn("unlisted synthetic ADR", guide)
        self.assertIn("[Roadmap](#document-docs-roadmap-md)", guide)
        self.assertIn("[Example](https://example.invalid)", guide)
        self.assertIn("included in the source ZIP", guide)
        self.assertIn("Sales import demo (included in the source ZIP: `docs/media/sales-import-demo.gif`)", guide)
        self.assertNotIn("!Sales import demo", guide)
        self.assertIn("![External image](https://example.invalid/image.png)", guide)
        first_build = archive.read_bytes()
        subprocess.run([sys.executable, str(script)], capture_output=True, check=True)
        self.assertEqual(archive.read_bytes(), first_build)
