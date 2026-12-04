"""Check exact totals and reject unsupported workbook value semantics."""

from hashlib import sha256
import json
from pathlib import Path
import subprocess
import sys
from unittest import TestCase

from scripts.sales_xlsx_fixture import add_shared_strings, add_styles, archive_parts, fixture_parts
from tools.sales_xlsx import MAX_DATA_ROWS, summarize_sales_xlsx
from tools.spec_harness import SpecError
from tools.xlsx_package import SHARED_STRINGS, STYLES, WORKBOOK_RELATIONSHIPS, WORKSHEET


ROOT = Path(__file__).resolve().parents[1]


class SalesXlsxTests(TestCase):
    def test_preserves_exact_cell_values_and_original_row_provenance(self) -> None:
        parts = fixture_parts()
        for with_styles in (False, True):
            with self.subTest(styles=with_styles):
                if with_styles:
                    add_styles(parts)
                source = archive_parts(parts.items())
                result = summarize_sales_xlsx(source)
                self.assertEqual(result.total, "0.09")
                self.assertEqual(result.source_lines, (2, 3))
                self.assertEqual(result.source_sha256, sha256(source).hexdigest())

    def test_reads_shared_strings_as_literal_values_and_checks_the_index(self) -> None:
        parts = fixture_parts()
        add_shared_strings(parts, ["first", "0.10"])
        parts[WORKSHEET] = parts[WORKSHEET].replace(
            b'<c r="A2" t="inlineStr"><is><t>first</t></is></c>',
            b'<c r="A2" t="s"><v>0</v></c>',
        ).replace(b'<c r="C2"><v>0.10</v></c>', b'<c r="C2" t="s"><v>1</v></c>')
        self.assertEqual(summarize_sales_xlsx(archive_parts(parts.items())).total, "0.09")
        for invalid in (b"99", b"-1"):
            with self.subTest(index=invalid), self.assertRaisesRegex(SpecError, "shared string index"):
                bad = parts[WORKSHEET].replace(b"<v>0</v>", b"<v>" + invalid + b"</v>")
                summarize_sales_xlsx(archive_parts((parts | {WORKSHEET: bad}).items()))
        parts[SHARED_STRINGS] = b"<wrong/>"
        with self.assertRaisesRegex(SpecError, "simple shared string table"):
            summarize_sales_xlsx(archive_parts(parts.items()))

    def test_rejects_formulas_hidden_data_and_invalid_table_coordinates(self) -> None:
        cases = (
            (b"<v>0.10</v>", b"<f>1/10</f><v>0.10</v>", "formula cells"),
            (b'<row r="2">', b'<row r="2" hidden="1">', "contiguous visible rows"),
            (b"<sheetData>", b"<cols><col hidden='1'/></cols><sheetData>", "visible, unmerged columns"),
            (b"</sheetData>", b"</sheetData><mergeCells/>", "visible, unmerged columns"),
            (b'r="B2"', b'r="D2"', "outside the supported table"),
            (b'r="C2"', b'r="C2" vm="1"', "outside the supported table"),
            (b"<t>MXN</t>", b"<t>USD</t>", "requires currency MXN"),
            (b"<t>second</t>", b"<t>first</t>", "repeats an order ID"),
            (b"<v>-0.01</v>", b"<v>-0.001</v>", "rounding policy"),
            (b"<v>0.10</v>", b"<v/>", "nonempty scalar"),
            (b"<v>0.10</v>", b"<wrong/>", "single literal value"),
            (b'r="C2"', b'r="C2" s="14"', "general-format decimal"),
        )
        for original, replacement, message in cases:
            with self.subTest(error=message), self.assertRaisesRegex(SpecError, message):
                parts = fixture_parts()
                parts[WORKSHEET] = parts[WORKSHEET].replace(original, replacement, 1)
                summarize_sales_xlsx(archive_parts(parts.items()))

    def test_rejects_date_style_inheritance_and_unlinked_style_tables(self) -> None:
        parts = fixture_parts()
        links = parts[WORKBOOK_RELATIONSHIPS]
        add_styles(parts, cell_number_format=14)
        with self.assertRaisesRegex(SpecError, "general-format decimal"):
            summarize_sales_xlsx(archive_parts(parts.items()))
        with self.assertRaisesRegex(SpecError, "styles require a workbook relationship"):
            summarize_sales_xlsx(archive_parts((parts | {WORKBOOK_RELATIONSHIPS: links}).items()))
        parts[STYLES] = b"<wrong/>"
        with self.assertRaisesRegex(SpecError, "SpreadsheetML style sheet"):
            summarize_sales_xlsx(archive_parts(parts.items()))

    def test_rejects_ambiguous_or_overridden_general_formats(self) -> None:
        parts = fixture_parts()
        add_styles(parts)
        original = parts[STYLES]
        for styles in (
            original.replace(b'<cellXfs><xf numFmtId="0" xfId="0"/></cellXfs>', b""),
            original.replace(b"</styleSheet>", b'<numFmts><numFmt numFmtId="0"/></numFmts></styleSheet>'),
        ):
            with self.subTest(), self.assertRaisesRegex(SpecError, "general-format decimal"):
                summarize_sales_xlsx(archive_parts((parts | {STYLES: styles}).items()))

    def test_bounds_row_count_before_interpreting_cells(self) -> None:
        parts = fixture_parts()
        parts[WORKSHEET] = parts[WORKSHEET].replace(b"</sheetData>", b"<row/>" * MAX_DATA_ROWS + b"</sheetData>")
        with self.assertRaisesRegex(SpecError, "at most 1,000 data rows"):
            summarize_sales_xlsx(archive_parts(parts.items()))

    def test_worker_exposes_verified_rows_and_fails_closed_on_formula_caches(self) -> None:
        command = [sys.executable, str(ROOT / "scripts/demo.py"), "--worker"]
        request = b'{"schema_version":1,"operation":"sales.summarize_xlsx"}\n'
        parts = fixture_parts()
        source = archive_parts(parts.items())
        result = subprocess.run(command, input=request + source, capture_output=True, check=True)
        response, payload = result.stdout.split(b"\n", 1)
        self.assertEqual(json.loads(response), {"schema_version": 1, "result": "sales.summarize_xlsx"})
        self.assertEqual(json.loads(payload), {
            "source_sha256": sha256(source).hexdigest(), "worksheet": "Sales", "source_rows": [2, 3],
            "xlsx_contract": "synthetic-sales-xlsx-v1", "rows": 2, "currency": "MXN", "total": "0.09",
        })
        parts[WORKSHEET] = parts[WORKSHEET].replace(b"<v>0.10</v>", b"<f>1/10</f><v>0.10</v>")
        rejected = subprocess.run(
            command, input=request + archive_parts(parts.items()), capture_output=True, check=False,
        )
        self.assertEqual(rejected.returncode, 1)
        self.assertEqual(rejected.stdout, b"")
        self.assertIn(b"formula cells are unsupported", rejected.stderr)
        self.assertNotIn(b"Traceback", rejected.stderr)
