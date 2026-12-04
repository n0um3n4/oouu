"""Exercise the sales workbook ZIP and XML limits with generated input."""

from io import BytesIO
from unittest import TestCase
from unittest.mock import patch
from warnings import catch_warnings, simplefilter
from zipfile import ZIP_BZIP2, ZipFile

from scripts.sales_xlsx_fixture import MAIN, archive_parts, fixture_parts
from tools.spec_harness import SpecError
from tools.xlsx_package import (
    MAX_PART_BYTES, MAX_SOURCE_BYTES, MAX_XML_DEPTH, MAX_XML_ELEMENTS, SHARED_STRINGS,
    WORKBOOK, WORKSHEET, SalesWorkbookParts,
)


class XlsxPackageTests(TestCase):
    def test_reads_the_allowlisted_parts(self) -> None:
        parts = fixture_parts()
        result = SalesWorkbookParts.from_snapshot(archive_parts(parts.items()))
        self.assertEqual(result.worksheet.tag, f"{{{MAIN}}}worksheet")
        self.assertIsNone(result.shared_strings)
        parts[SHARED_STRINGS] = f'<sst xmlns="{MAIN}"><si><t>synthetic</t></si></sst>'.encode()
        populated = SalesWorkbookParts.from_snapshot(archive_parts(parts.items()))
        self.assertEqual(populated.shared_strings.tag, f"{{{MAIN}}}sst")

    def test_rejects_missing_duplicate_and_unrecognized_members(self) -> None:
        parts = fixture_parts()
        missing = [(name, data) for name, data in parts.items() if name != WORKBOOK]
        with self.assertRaisesRegex(SpecError, "missing or unsupported"):
            SalesWorkbookParts.from_snapshot(archive_parts(missing))
        for name in ("xl/vbaProject.bin", "../sheet1.xml", "xl/worksheets/sheet2.xml"):
            with self.subTest(part=name), self.assertRaisesRegex(SpecError, "unsupported"):
                SalesWorkbookParts.from_snapshot(archive_parts([*parts.items(), (name, b"<x/>")]))
        with catch_warnings():
            simplefilter("ignore", UserWarning)
            repeated = archive_parts([*parts.items(), (WORKSHEET, b"<x/>")])
        with self.assertRaisesRegex(SpecError, "duplicate ZIP"):
            SalesWorkbookParts.from_snapshot(repeated)

    def test_rejects_unsupported_compression_and_invalid_archives(self) -> None:
        with self.assertRaisesRegex(SpecError, "valid ZIP"):
            SalesWorkbookParts.from_snapshot(b"not a workbook")
        buffer = BytesIO()
        with ZipFile(buffer, "w", compression=ZIP_BZIP2) as archive:
            for name, data in fixture_parts().items():
                archive.writestr(name, data)
        with self.assertRaisesRegex(SpecError, "unencrypted ZIP parts"):
            SalesWorkbookParts.from_snapshot(buffer.getvalue())

    def test_bounds_snapshot_and_expanded_part_sizes(self) -> None:
        with self.assertRaisesRegex(SpecError, "snapshot limit"):
            SalesWorkbookParts.from_snapshot(b"x" * (MAX_SOURCE_BYTES + 1))
        parts = fixture_parts()
        parts[WORKSHEET] = b"x" * (MAX_PART_BYTES + 1)
        with self.assertRaisesRegex(SpecError, "expanded XML size"):
            SalesWorkbookParts.from_snapshot(archive_parts(parts.items()))
        parts[WORKSHEET] = b"x" * MAX_PART_BYTES
        parts[WORKBOOK] = b"x" * MAX_PART_BYTES
        with self.assertRaisesRegex(SpecError, "expanded XML size"):
            SalesWorkbookParts.from_snapshot(archive_parts(parts.items()))

    def test_rejects_a_part_that_does_not_match_its_declared_size(self) -> None:
        data = archive_parts(fixture_parts().items())
        with patch.object(ZipFile, "open", return_value=BytesIO(b"")), \
             self.assertRaisesRegex(SpecError, "part size differs"):
            SalesWorkbookParts.from_snapshot(data)

    def test_rejects_unsafe_or_malformed_xml_before_parsing_values(self) -> None:
        cases = (
            (b"<x>\xff</x>", "UTF-8"),
            (b"<!DOCTYPE x><x/>", "document type"),
            (b"<x>", "malformed XML"),
            (b"<x>" * (MAX_XML_DEPTH + 1) + b"</x>" * (MAX_XML_DEPTH + 1), "nesting"),
            (b"<x>" + b"<y/>" * MAX_XML_ELEMENTS + b"</x>", "element limits"),
        )
        for content, message in cases:
            with self.subTest(error=message), self.assertRaisesRegex(SpecError, message):
                parts = fixture_parts()
                parts[WORKSHEET] = content
                SalesWorkbookParts.from_snapshot(archive_parts(parts.items()))
