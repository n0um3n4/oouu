#!/usr/bin/env python3
"""Verify the synthetic sales fixture and write its report and draft."""

from dataclasses import asdict
import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools.sales_csv import CONTRACT_ID, CURRENCY, MAX_SOURCE_BYTES  # noqa: E402
from tools.sales_preview import VerifiedSalesReport, draft_sales_email  # noqa: E402
from tools.sales_source import SOURCE_NAME, read_sales_fixture  # noqa: E402


def build_preview(data: bytes) -> dict[str, object]:
    report = VerifiedSalesReport.from_snapshot(data)
    summary = report.summary
    return {
        "source": f"included synthetic {SOURCE_NAME}",
        "source_sha256": summary.source_sha256,
        "source_lines": summary.source_lines,
        "csv_contract": CONTRACT_ID,
        "rows": len(summary.source_lines),
        "currency": CURRENCY,
        "total": summary.total,
        "report": {"content_type": "text/plain", "body": report.body},
        "draft": asdict(draft_sales_email(report)),
        "inference": "not_run", "email": "not_sent",
        "scope": "deterministic specification example only",
    }


def main() -> None:
    args = sys.argv[1:]
    if args == ["--stdin"]:
        data = sys.stdin.buffer.read(MAX_SOURCE_BYTES + 1)
    elif not args:
        data = read_sales_fixture(ROOT / "examples")
    else:
        raise SystemExit("usage: demo.py [--stdin]")
    serialized = json.dumps(build_preview(data), indent=2)
    if not args:
        (ROOT / "quality" / "demo-result.json").write_text(serialized + "\n", encoding="utf-8")
    print(serialized)


if __name__ == "__main__":
    main()
