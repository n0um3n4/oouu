#!/usr/bin/env python3
"""Verify the synthetic sales fixture and write its report and draft."""

from dataclasses import asdict
import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools.sales_csv import CONTRACT_ID, CURRENCY, MAX_SOURCE_BYTES, SalesSummary, summarize_sales  # noqa: E402
from tools.sales_preview import VerifiedSalesReport, draft_sales_email  # noqa: E402
from tools.sales_source import SOURCE_NAME, read_sales_fixture  # noqa: E402


def summary_fields(summary: SalesSummary) -> dict[str, object]:
    return {
        "source_sha256": summary.source_sha256,
        "source_lines": summary.source_lines,
        "csv_contract": CONTRACT_ID,
        "rows": len(summary.source_lines),
        "currency": CURRENCY,
        "total": summary.total,
    }


def build_preview(data: bytes) -> dict[str, object]:
    report = VerifiedSalesReport.from_snapshot(data)
    return {
        "source": f"included synthetic {SOURCE_NAME}",
        **summary_fields(report.summary),
        "report": {"content_type": "text/plain", "body": report.body},
        "draft": asdict(draft_sales_email(report)),
        "inference": "not_run", "email": "not_sent",
        "scope": "deterministic specification example only",
    }


def build_summary(data: bytes) -> dict[str, object]:
    return summary_fields(summarize_sales(data))


OPERATIONS = {
    b'{"schema_version":1,"operation":"sales.preview"}\n': ("sales.preview", build_preview),
    b'{"schema_version":1,"operation":"sales.summarize"}\n': ("sales.summarize", build_summary),
}
MAX_HEADER_BYTES = max(map(len, OPERATIONS))


def worker_response() -> str:
    stdin = sys.stdin.buffer
    selected = OPERATIONS.get(stdin.readline(MAX_HEADER_BYTES + 1))
    if selected is None:
        raise SystemExit("invalid sales worker request header")
    name, handler = selected
    data = stdin.read(MAX_SOURCE_BYTES + 1)
    response = json.dumps({"schema_version": 1, "result": name}, separators=(",", ":"))
    payload = json.dumps(handler(data), indent=2)
    return f"{response}\n{payload}"


def main() -> None:
    args = sys.argv[1:]
    if args == ["--worker"]:
        print(worker_response())
        return
    if args == ["--stdin"]:
        data = sys.stdin.buffer.read(MAX_SOURCE_BYTES + 1)
    elif not args:
        data = read_sales_fixture(ROOT / "examples")
    else:
        raise SystemExit("usage: demo.py [--stdin | --worker]")
    serialized = json.dumps(build_preview(data), indent=2)
    if not args:
        (ROOT / "quality" / "demo-result.json").write_text(serialized + "\n", encoding="utf-8")
    print(serialized)


if __name__ == "__main__":
    main()
