"""Verify the sales worksheet identity and internal package links."""

from unittest import TestCase

from scripts.sales_xlsx_fixture import MAIN, PACKAGE_REL, add_shared_strings, archive_parts, fixture_parts
from tools.spec_harness import SpecError
from tools.xlsx_package import (
    CONTENT_TYPES, PACKAGE_RELATIONSHIPS, WORKBOOK, WORKBOOK_RELATIONSHIPS, WORKSHEET,
)
from tools.xlsx_sheet import SalesWorksheet


class XlsxSheetTests(TestCase):
    def test_resolves_the_single_sales_sheet_and_optional_linked_strings(self) -> None:
        parts = fixture_parts()
        result = SalesWorksheet.from_snapshot(archive_parts(parts.items()))
        self.assertEqual(result.sheet.tag, f"{{{MAIN}}}worksheet")
        self.assertIsNone(result.shared_strings)
        add_shared_strings(parts, ["amount"])
        parts[WORKBOOK_RELATIONSHIPS] = parts[WORKBOOK_RELATIONSHIPS].replace(
            b'Target="worksheets/sheet1.xml"', b'Target="/xl/worksheets/sheet1.xml"',
        )
        result = SalesWorksheet.from_snapshot(archive_parts(parts.items()))
        self.assertEqual(result.shared_strings[0][0].text, "amount")

    def test_rejects_inconsistent_or_unsupported_content_and_sheet_declarations(self) -> None:
        parts = fixture_parts()
        cases = (
            (CONTENT_TYPES, b"<invalid/>", "content types manifest"),
            (CONTENT_TYPES, parts[CONTENT_TYPES].replace(b".sheet.main", b".macroEnabled"),
             "unsupported workbook"),
            (WORKSHEET, b"<invalid/>", "SpreadsheetML workbook and worksheet"),
            (WORKBOOK, parts[WORKBOOK].replace(b"<sheets>", b"<sheets><sheet/>"),
             "exactly one worksheet"),
            (WORKBOOK, parts[WORKBOOK].replace(b'name="Sales"', b'name="Other"'),
             "visible Sales worksheet"),
            (WORKBOOK, parts[WORKBOOK].replace(b'name="Sales"', b'name="Sales" state="hidden"'),
             "visible Sales worksheet"),
            (WORKBOOK, parts[WORKBOOK].replace(b'r:id="rId1"', b'r:id="rIdMissing"'),
             "worksheet link"),
            (WORKBOOK, parts[WORKBOOK].replace(b"<sheets>", b"<externalReferences/><sheets>"),
             "external references"),
        )
        for name, data, message in cases:
            with self.subTest(error=message), self.assertRaisesRegex(SpecError, message):
                SalesWorksheet.from_snapshot(archive_parts((parts | {name: data}).items()))

    def test_rejects_external_misdirected_or_missing_relationships(self) -> None:
        parts = fixture_parts()
        links = parts[WORKBOOK_RELATIONSHIPS]
        for changed, message in (
            (b"<invalid/>", "relationship manifest"),
            (links.replace(b'Target=', b'TargetMode="External" Target='), "external relationship"),
            (links.replace(b"worksheets/sheet1.xml", b"../outside.xml"), "outside the supported package"),
            (links.replace(b'Id="rId1"', b'Id=""'), "unsupported or external"),
        ):
            with self.subTest(error=message), self.assertRaisesRegex(SpecError, message):
                parts[WORKBOOK_RELATIONSHIPS] = changed
                SalesWorksheet.from_snapshot(archive_parts(parts.items()))
        parts = fixture_parts()
        parts[PACKAGE_RELATIONSHIPS] = f'<Relationships xmlns="{PACKAGE_REL}"/>'.encode()
        with self.assertRaisesRegex(SpecError, "must link to its workbook"):
            SalesWorksheet.from_snapshot(archive_parts(parts.items()))
        parts = fixture_parts()
        original_links = parts[WORKBOOK_RELATIONSHIPS]
        add_shared_strings(parts, ["amount"])
        parts[WORKBOOK_RELATIONSHIPS] = original_links
        with self.assertRaisesRegex(SpecError, "shared strings require"):
            SalesWorksheet.from_snapshot(archive_parts(parts.items()))
