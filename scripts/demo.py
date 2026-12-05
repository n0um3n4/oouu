#!/usr/bin/env python3
"""Verify the synthetic sales fixture and write its report and draft."""

from dataclasses import asdict
from io import BytesIO
import json
from pathlib import Path
import socket
import stat
import sys
from time import monotonic, sleep
from typing import BinaryIO

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools.sales_csv import CONTRACT_ID, CURRENCY, HEADER, MAPPED_CONTRACT_ID, MAX_SOURCE_BYTES  # noqa: E402
from tools.sales_csv import SalesSummary, summarize_csv_import  # noqa: E402
from tools.sales_preview import VerifiedSalesReport, draft_sales_email  # noqa: E402
from tools.sales_source import SOURCE_NAME, read_sales_fixture  # noqa: E402
from tools.sales_table import CANONICAL_COLUMNS  # noqa: E402
from tools.sales_xlsx import CONTRACT_ID as XLSX_CONTRACT_ID, summarize_sales_xlsx  # noqa: E402
from tools.spec_harness import SpecError  # noqa: E402
from tools.xlsx_sheet import SHEET_NAME  # noqa: E402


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
    summary, columns = summarize_csv_import(data)
    fields = summary_fields(summary)
    if columns != CANONICAL_COLUMNS:
        fields["csv_contract"] = MAPPED_CONTRACT_ID
        fields["source_columns"] = dict(zip(HEADER, columns.by_role, strict=True))
    return fields


def build_xlsx_summary(data: bytes) -> dict[str, object]:
    summary = summarize_sales_xlsx(data)
    return {
        "source_sha256": summary.source_sha256,
        "worksheet": SHEET_NAME,
        "source_rows": summary.source_lines,
        "xlsx_contract": XLSX_CONTRACT_ID,
        "rows": len(summary.source_lines),
        "currency": CURRENCY,
        "total": summary.total,
    }


OPERATIONS = {
    b'{"schema_version":1,"operation":"sales.preview"}\n': ("sales.preview", build_preview),
    b'{"schema_version":1,"operation":"sales.summarize"}\n': ("sales.summarize", build_summary),
    b'{"schema_version":1,"operation":"sales.summarize_xlsx"}\n': ("sales.summarize_xlsx", build_xlsx_summary),
}
MAX_HEADER_BYTES = max(map(len, OPERATIONS))
MAX_REQUEST_BYTES = MAX_HEADER_BYTES + MAX_SOURCE_BYTES


def worker_response(source: BinaryIO) -> str:
    selected = OPERATIONS.get(source.readline(MAX_HEADER_BYTES + 1))
    if selected is None:
        raise SystemExit("invalid sales worker request header")
    name, handler = selected
    data = source.read(MAX_SOURCE_BYTES + 1)
    response = json.dumps({"schema_version": 1, "result": name}, separators=(",", ":"))
    try:
        payload = json.dumps(handler(data), indent=2)
    except SpecError as error:
        raise SystemExit(str(error)) from None
    return f"{response}\n{payload}"


def remaining_time(deadline: float) -> float:
    remaining = deadline - monotonic()
    if remaining <= 0:
        raise TimeoutError("sales worker slot deadline expired")
    return remaining


def read_request(connection: socket.socket, deadline: float) -> BytesIO:
    request = bytearray()
    while len(request) <= MAX_REQUEST_BYTES:
        connection.settimeout(remaining_time(deadline))
        chunk = connection.recv(min(64 * 1024, MAX_REQUEST_BYTES + 1 - len(request)))
        if not chunk:
            return BytesIO(request)
        request.extend(chunk)
    raise SystemExit("sales worker request exceeds frame limit")


def run_worker_slot(path: Path, *, timeout: float = 15) -> None:
    """Handle one request on the trusted caller's private slot socket."""
    mode = path.parent.lstat().st_mode
    if not stat.S_ISDIR(mode) or mode & 0o077:
        raise SystemExit("sales worker socket requires a private slot directory")
    deadline = monotonic() + timeout
    while True:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as connection:
            connection.settimeout(remaining_time(deadline))
            try:
                connection.connect(str(path))
            except (FileNotFoundError, ConnectionRefusedError):
                sleep(min(0.01, remaining_time(deadline)))
                continue
            request = read_request(connection, deadline)
            payload = (worker_response(request) + "\n").encode("utf-8")
            connection.settimeout(remaining_time(deadline))
            connection.sendall(payload)
            return


def main() -> None:
    args = sys.argv[1:]
    if args == ["--worker"]:
        print(worker_response(sys.stdin.buffer))
        return
    if len(args) == 2 and args[0] == "--socket":
        run_worker_slot(Path(args[1]))
        return
    if args == ["--stdin"]:
        data = sys.stdin.buffer.read(MAX_SOURCE_BYTES + 1)
    elif not args:
        data = read_sales_fixture(ROOT / "examples")
    else:
        raise SystemExit("usage: demo.py [--stdin | --worker | --socket PATH]")
    serialized = json.dumps(build_preview(data), indent=2)
    if not args:
        (ROOT / "quality" / "demo-result.json").write_text(serialized + "\n", encoding="utf-8")
    print(serialized)


if __name__ == "__main__":
    main()
