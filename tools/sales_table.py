"""Validate rows and compute exact totals for the fixed sales table."""

from dataclasses import dataclass
from hashlib import sha256
import re
from typing import Iterable

from tools.spec_harness import SpecError, sum_amounts


MAX_SOURCE_BYTES = 1024 * 1024
CURRENCY = "MXN"
HEADER = ["order_id", "currency", "amount"]
_ORDER_ID = re.compile(r"[A-Za-z0-9][A-Za-z0-9_-]{0,63}")


@dataclass(frozen=True)
class SalesSummary:
    source_sha256: str
    source_lines: tuple[int, ...]
    total: str


def summarize_rows(
    rows: Iterable[tuple[int, list[str]]], data: bytes, *, source: str, position: str,
) -> SalesSummary:
    records = iter(rows)
    header = next(records, None)
    if header is None or header[1] != HEADER:
        raise SpecError(f"{source} requires the header {','.join(HEADER)}")
    order_ids: set[str] = set()
    amounts: list[str] = []
    lines: list[int] = []
    for line, row in records:
        location = f"{source} {position} {line}"
        if len(row) != len(HEADER):
            raise SpecError(f"{location} requires exactly three fields")
        order_id, currency, amount = row
        if not _ORDER_ID.fullmatch(order_id):
            raise SpecError(f"{location} has an invalid order ID")
        if order_id in order_ids:
            raise SpecError(f"{location} repeats an order ID")
        if currency != CURRENCY:
            raise SpecError(f"{location} requires currency {CURRENCY}")
        order_ids.add(order_id)
        amounts.append(amount)
        lines.append(line)
    if not lines:
        raise SpecError(f"{source} requires at least one data row")
    return SalesSummary(sha256(data).hexdigest(), tuple(lines), sum_amounts(amounts, scale=2))
