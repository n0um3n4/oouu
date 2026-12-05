"""Check that release validation tracks new indexed architecture decisions."""

from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from scripts.validate_blueprint import count_indexed_records


class IndexedRecordsTests(unittest.TestCase):
    def test_requires_a_complete_index_and_accepts_added_records(self) -> None:
        with TemporaryDirectory() as temporary:
            folder = Path(temporary)
            for number in (1, 2, 3):
                (folder / f"ADR-{number:03}.md").write_text("# Synthetic decision\n", encoding="utf-8")
            index = folder / "README.md"
            links = "[First](ADR-001.md)\n[Second](ADR-002.md)\n[Third](ADR-003.md)\n"
            index.write_text(links, encoding="utf-8")
            self.assertEqual(count_indexed_records(folder, "ADR", 2), 3)
            with self.assertRaises(AssertionError):
                count_indexed_records(folder, "ADR", 4)
            index.write_text(links + "[Repeated](ADR-003.md)\n", encoding="utf-8")
            with self.assertRaises(AssertionError):
                count_indexed_records(folder, "ADR", 2)
            index.write_text(links, encoding="utf-8")
            (folder / "ADR-002.md").unlink()
            with self.assertRaises(AssertionError):
                count_indexed_records(folder, "ADR", 2)
