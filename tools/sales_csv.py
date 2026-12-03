"""Read the versioned synthetic sales CSV contract and verify its exact total."""

import csv
from dataclasses import dataclass
from hashlib import sha256
from io import StringIO
import re

from tools.spec_harness import SpecError, sum_amounts


CONTRACT_ID = "synthetic-sales-csv-v1"
MAX_SOURCE_BYTES = 1024 * 1024
CURRENCY = "MXN"
HEADER = ["order_id", "currency", "amount"]
_ORDER_ID = re.compile(r"[A-Za-z0-9][A-Za-z0-9_-]{0,63}")


@dataclass(frozen=True)
class SalesSummary:
    source_sha256: str
    source_lines: tuple[int, ...]
    total: str


def summarize_sales(data: bytes) -> SalesSummary:
    """Summarize an immutable UTF-8 snapshot under the fixed fixture policy."""
    if len(data) > MAX_SOURCE_BYTES:
        raise SpecError("sales CSV exceeds the 1 MiB fixture limit")
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError as error:
        raise SpecError("sales CSV must use UTF-8") from error

    reader = csv.reader(StringIO(text, newline=""), dialect="excel", strict=True)
    order_ids: set[str] = set()
    amounts: list[str] = []
    lines: list[int] = []
    try:
        if next(reader, None) != HEADER:
            raise SpecError("sales CSV requires the header order_id,currency,amount")
        for row in reader:
            line = reader.line_num
            if len(row) != len(HEADER):
                raise SpecError(f"sales CSV line {line} requires exactly three fields")
            order_id, currency, amount = row
            if not _ORDER_ID.fullmatch(order_id):
                raise SpecError(f"sales CSV line {line} has an invalid order ID")
            if order_id in order_ids:
                raise SpecError(f"sales CSV line {line} repeats an order ID")
            if currency != CURRENCY:
                raise SpecError(f"sales CSV line {line} requires currency {CURRENCY}")
            order_ids.add(order_id)
            amounts.append(amount)
            lines.append(line)
    except csv.Error as error:
        raise SpecError(f"malformed sales CSV near line {reader.line_num}") from error

    if not lines:
        raise SpecError("sales CSV requires at least one data row")
    return SalesSummary(sha256(data).hexdigest(), tuple(lines), sum_amounts(amounts, scale=2))
