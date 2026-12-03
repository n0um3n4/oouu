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


def main() -> None:
    with (ROOT / "examples" / "sales.fixture.csv").open("rb") as stream:
        report = VerifiedSalesReport.from_snapshot(stream.read(MAX_SOURCE_BYTES + 1))
    summary = report.summary
    result = {
        "source": "included synthetic sales.fixture.csv",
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
    (ROOT / "quality" / "demo-result.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
