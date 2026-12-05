"""Exercise the fixed CSV policy and its synthetic demo entry point."""

from hashlib import sha256
import json
from pathlib import Path
import runpy
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest

from tools.sales_csv import CONTRACT_ID, MAPPED_CONTRACT_ID, MAX_SOURCE_BYTES, summarize_sales
from tools.sales_preview import VerifiedSalesReport, draft_sales_email
from tools.spec_harness import SpecError


ROOT = Path(__file__).resolve().parents[1]
HEADER = b"order_id,currency,amount\n"


class SalesCsvTests(unittest.TestCase):
    def test_exact_total_and_provenance_for_quoted_rows(self) -> None:
        source = HEADER + b'"first","MXN","0.10"\r\nsecond,MXN,-0.01\r\n'
        summary = summarize_sales(source)
        self.assertEqual(summary.total, "0.09")
        self.assertEqual(summary.source_lines, (2, 3))
        self.assertEqual(summary.source_sha256, sha256(source).hexdigest())

    def test_rejects_malformed_or_ambiguous_input(self) -> None:
        cases = (
            (b"", "requires the header"),
            (b"order_id,amount,currency\n", "requires the header"),
            (HEADER, "at least one data row"),
            (HEADER + b"\xff", "must use UTF-8"),
            (HEADER + b"a,MXN\n", "line 2 requires exactly three fields"),
            (HEADER + b'a,MXN,"0.01\n', "malformed sales CSV"),
            (HEADER + b"'not an ID',MXN,1\n", "invalid order ID"),
            (HEADER + b"a,MXN,1\na,MXN,2\n", "line 3 repeats an order ID"),
            (HEADER + b"a,USD,1\n", "requires currency MXN"),
            (HEADER + b"a,MXN,\n", "canonical decimal string"),
            (HEADER + b'a,MXN,"1,23"\n', "canonical decimal string"),
            (HEADER + b"a,MXN,1.234\n", "explicit rounding policy"),
            (b"x" * (MAX_SOURCE_BYTES + 1), "exceeds the 1 MiB"),
        )
        for source, expected in cases:
            with self.subTest(expected=expected), self.assertRaisesRegex(SpecError, expected):
                summarize_sales(source)

    def test_report_requires_the_reviewed_snapshot_even_if_totals_match(self) -> None:
        source = (ROOT / "examples" / "sales.fixture.csv").read_bytes()
        changed = source.replace(b"demo-001", b"demo-999")
        self.assertEqual(summarize_sales(changed).total, "10.00")
        with self.assertRaisesRegex(AssertionError, "reviewed snapshot"):
            VerifiedSalesReport.from_snapshot(changed)
        changed_total = source.replace(b"0.10", b"0.11")
        with self.assertRaisesRegex(AssertionError, "fixture total changed"):
            VerifiedSalesReport.from_snapshot(changed_total)

    def test_draft_binds_to_report_body(self) -> None:
        source = (ROOT / "examples" / "sales.fixture.csv").read_bytes()
        report = VerifiedSalesReport.from_snapshot(source)
        draft = draft_sales_email(report)
        self.assertEqual(draft.body, report.body)
        self.assertEqual(draft.report_body_sha256, sha256(report.body.encode("utf-8")).hexdigest())
        self.assertEqual(draft.state, "DRAFT")
        self.assertEqual(draft.recipient, "sales-preview@example.invalid")

    def test_loading_demo_does_not_process_data(self) -> None:
        module = runpy.run_path(str(ROOT / "scripts" / "demo.py"))
        self.assertTrue(callable(module["main"]))

    def test_worker_summarizes_only_supported_csv_input(self) -> None:
        command = [sys.executable, str(ROOT / "scripts" / "demo.py"), "--worker"]
        summarize = b'{"schema_version":1,"operation":"sales.summarize"}\n'
        preview = b'{"schema_version":1,"operation":"sales.preview"}\n'
        source = HEADER + b"one,MXN,0.10\ntwo,MXN,-0.01\n"
        result = subprocess.run(command, input=summarize + source, capture_output=True, check=True)
        header, payload = result.stdout.split(b"\n", 1)
        self.assertEqual(json.loads(header), {"schema_version": 1, "result": "sales.summarize"})
        self.assertEqual(json.loads(payload), {
            "source_sha256": sha256(source).hexdigest(), "source_lines": [2, 3],
            "csv_contract": CONTRACT_ID, "rows": 2, "currency": "MXN", "total": "0.09",
        })
        for request, error in (
            (summarize + source.replace(b"two,MXN", b"two,USD"), b"requires currency MXN"),
            (preview + source, b"fixture total changed unexpectedly"),
        ):
            with self.subTest(error=error):
                rejected = subprocess.run(command, input=request, capture_output=True, check=False)
                self.assertEqual(rejected.returncode, 1)
                self.assertEqual(rejected.stdout, b"")
                self.assertIn(error, rejected.stderr)

    def test_worker_reports_recognized_columns_in_any_order(self) -> None:
        command = [sys.executable, str(ROOT / "scripts" / "demo.py"), "--worker"]
        request = b'{"schema_version":1,"operation":"sales.summarize"}\n'
        source = (ROOT / "examples" / "sales-mapped.fixture.csv").read_bytes()
        for snapshot, columns in (
            (source, {"order_id": "folio_pedido", "currency": "codigo_moneda", "amount": "importe_venta"}),
            (source.replace(b"importe_venta,codigo_moneda,folio_pedido", b'"amount",iso_currency,order_number'),
             {"order_id": "order_number", "currency": "iso_currency", "amount": "amount"}),
            (source.replace(b"importe_venta,codigo_moneda,folio_pedido", b"amount,currency,order_id"),
             {"order_id": "order_id", "currency": "currency", "amount": "amount"}),
        ):
            with self.subTest(columns=columns):
                result = subprocess.run(command, input=request + snapshot, capture_output=True, check=True)
                header, payload = result.stdout.split(b"\n", 1)
                self.assertEqual(json.loads(header), {"schema_version": 1, "result": "sales.summarize"})
                self.assertEqual(json.loads(payload), {
                    "csv_contract": MAPPED_CONTRACT_ID, "source_columns": columns,
                    "source_sha256": sha256(snapshot).hexdigest(), "source_lines": [2, 3],
                    "rows": 2, "currency": "MXN", "total": "0.09",
                })

    def test_worker_refuses_uncertain_headers_and_invalid_mapped_rows(self) -> None:
        command = [sys.executable, str(ROOT / "scripts" / "demo.py"), "--worker"]
        request = b'{"schema_version":1,"operation":"sales.summarize"}\n'
        cases = (
            (b"", b"exactly three headers"),
            (b"amount,currency,customer_id\n", b"recognized header for order_id"),
            (b"order_id,order_id,currency\n", b"recognized header for order_id"),
            (b"order_id,folio_pedido,currency\n", b"recognized header for order_id"),
            (b"order_id,currency,amount,date\n", b"exactly three headers"),
            (b"monto_venta,moneda,id_pedido\n0.10,MXN\n", b"requires exactly three fields"),
            (b"monto_venta,moneda,id_pedido\n0.10,USD,a\n", b"requires currency MXN"),
        )
        for snapshot, expected in cases:
            with self.subTest(snapshot=snapshot):
                result = subprocess.run(command, input=request + snapshot, capture_output=True, check=False)
                self.assertEqual(result.returncode, 1)
                self.assertEqual(result.stdout, b"")
                self.assertIn(expected, result.stderr)

    def test_demo_reports_same_input_digest_and_does_not_change_source(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            for name in ("examples/sales.fixture.csv", "scripts/demo.py",
                         "tools/sales_csv.py", "tools/sales_mapping.py", "tools/sales-header-evidence-v1.json",
                         "tools/sales_preview.py", "tools/sales_table.py",
                         "tools/sales_source.py", "examples/sales-previous.fixture.csv",
                         "tools/sales_xlsx.py", "tools/xlsx_package.py", "tools/xlsx_sheet.py",
                         "tools/spec_harness.py", "tools/__init__.py"):
                target = root / name
                target.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(ROOT / name, target)
            (root / "quality").mkdir()
            source = root / "examples" / "sales.fixture.csv"
            before = source.read_bytes()
            result = subprocess.run(
                [sys.executable, str(root / "scripts" / "demo.py")],
                cwd=root, capture_output=True, text=True, check=True,
            )
            report = json.loads(result.stdout)
            stored = (root / "quality" / "demo-result.json").read_text(encoding="utf-8")
            self.assertEqual(report, json.loads(stored))
            self.assertEqual(source.read_bytes(), before)
            self.assertEqual(report["source_sha256"], sha256(before).hexdigest())
            self.assertEqual(report["source_lines"], [2, 3, 4, 5])
            self.assertEqual(report["csv_contract"], CONTRACT_ID)
            self.assertEqual(report["total"], "10.00")
            body = report["report"]["body"]
            self.assertIn("Total: MXN 10.00", body)
            self.assertIn("sales.fixture.csv, lines 2, 3, 4, 5", body)
            self.assertIn(report["source_sha256"], body)
            self.assertEqual(report["draft"]["body"], body)
            self.assertEqual(report["draft"]["state"], "DRAFT")
            self.assertEqual(report["inference"], "not_run")
            self.assertEqual(report["email"], "not_sent")
            source.write_bytes(HEADER + b"changed,MXN,1.00\n")
            command = [sys.executable, str(root / "scripts" / "demo.py")]
            piped = subprocess.run(
                [*command, "--stdin"], cwd=root, input=before, capture_output=True, check=True,
            )
            self.assertEqual(json.loads(piped.stdout), report)

            framed = subprocess.run(
                [*command, "--worker"], cwd=root,
                input=b'{"schema_version":1,"operation":"sales.preview"}\n' + before,
                capture_output=True, check=True,
            )
            header, payload = framed.stdout.split(b"\n", 1)
            self.assertEqual(json.loads(header), {"schema_version": 1, "result": "sales.preview"})
            self.assertEqual(payload.decode("utf-8"), stored)
            bad_frame = subprocess.run(
                [*command, "--worker"], cwd=root, input=before, capture_output=True, check=False,
            )
            self.assertEqual(bad_frame.stdout, b"")
            self.assertEqual(bad_frame.returncode, 1)
            self.assertIn(b"invalid sales worker request header", bad_frame.stderr)
            self.assertEqual((root / "quality" / "demo-result.json").read_text(encoding="utf-8"), stored)
            invalid = subprocess.run(
                [*command, "--unexpected"], cwd=root, capture_output=True, text=True, check=False,
            )
            self.assertEqual(invalid.returncode, 1)
            self.assertIn("usage: demo.py", invalid.stderr)
            failed = subprocess.run(
                [sys.executable, str(root / "scripts" / "demo.py")],
                cwd=root, capture_output=True, text=True, check=False,
            )
            self.assertEqual(failed.returncode, 1)
            self.assertIn("fixture total changed unexpectedly", failed.stderr)
            self.assertEqual((root / "quality" / "demo-result.json").read_text(), stored)
