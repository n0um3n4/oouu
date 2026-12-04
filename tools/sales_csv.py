"""Read the versioned synthetic sales CSV contract and verify its exact total."""

import csv
from io import StringIO

from tools.sales_table import CURRENCY as CURRENCY, HEADER as HEADER
from tools.sales_table import MAX_SOURCE_BYTES, SalesSummary, summarize_rows
from tools.spec_harness import SpecError


CONTRACT_ID = "synthetic-sales-csv-v1"


def summarize_sales(data: bytes) -> SalesSummary:
    """Summarize an immutable UTF-8 snapshot under the fixed fixture policy."""
    if len(data) > MAX_SOURCE_BYTES:
        raise SpecError("sales CSV exceeds the 1 MiB fixture limit")
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError as error:
        raise SpecError("sales CSV must use UTF-8") from error

    reader = csv.reader(StringIO(text, newline=""), dialect="excel", strict=True)
    try:
        rows = ((reader.line_num, row) for row in reader)
        return summarize_rows(rows, data, source="sales CSV", position="line")
    except csv.Error as error:
        raise SpecError(f"malformed sales CSV near line {reader.line_num}") from error
