#!/usr/bin/env python3
"""Compute an exact result from the included synthetic sales CSV."""

import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools.sales_csv import CONTRACT_ID, CURRENCY, MAX_SOURCE_BYTES, summarize_sales  # noqa: E402


def main() -> None:
    with (ROOT / "examples" / "sales.fixture.csv").open("rb") as stream:
        summary = summarize_sales(stream.read(MAX_SOURCE_BYTES + 1))
    result = {
        "source": "included synthetic sales.fixture.csv",
        "source_sha256": summary.source_sha256,
        "source_lines": summary.source_lines,
        "csv_contract": CONTRACT_ID,
        "rows": len(summary.source_lines),
        "currency": CURRENCY,
        "total": summary.total,
        "inference": "not_run", "email": "not_sent",
        "scope": "deterministic specification example only",
    }
    if result["total"] != "10.00":
        raise AssertionError("fixture total changed unexpectedly")
    (ROOT / "quality" / "demo-result.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
