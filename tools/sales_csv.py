"""Read the versioned synthetic sales CSV contract and verify its exact total."""

import csv
from collections.abc import Iterator
from io import StringIO
from itertools import chain

from tools.sales_mapping import SalesField, UniqueHeader, inspect_header
from tools.sales_table import CURRENCY as CURRENCY, HEADER as HEADER
from tools.sales_table import MAX_SOURCE_BYTES, SalesColumns, SalesSummary, summarize_rows
from tools.spec_harness import SpecError


CONTRACT_ID = "synthetic-sales-csv-v1"
MAPPED_CONTRACT_ID = "synthetic-sales-csv-v2"


def summarize_sales(data: bytes) -> SalesSummary:
    """Summarize an immutable UTF-8 snapshot under the fixed fixture policy."""
    return summarize_rows(read_rows(data), data, source="sales CSV", position="line")


def summarize_csv_import(data: bytes) -> tuple[SalesSummary, SalesColumns]:
    rows = read_rows(data)
    header = next(rows, None)
    if header is None or len(header[1]) != len(HEADER):
        raise SpecError("sales CSV requires exactly three headers")
    names = []
    for role in HEADER:
        field = SalesField(role)
        evidence = inspect_header(field, header[1])
        if not isinstance(evidence, UniqueHeader):
            raise SpecError(f"sales CSV requires one recognized header for {field.value}")
        names.append(evidence.name)
    if len(set(names)) != len(HEADER):
        raise SpecError("sales CSV requires distinct headers for its three roles")
    columns = SalesColumns(tuple(header[1]), tuple(names))
    summary = summarize_rows(chain((header,), rows), data, source="sales CSV", position="line", columns=columns)
    return summary, columns


def read_rows(data: bytes) -> Iterator[tuple[int, list[str]]]:
    if len(data) > MAX_SOURCE_BYTES:
        raise SpecError("sales CSV exceeds the 1 MiB fixture limit")
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError as error:
        raise SpecError("sales CSV must use UTF-8") from error

    reader = csv.reader(StringIO(text, newline=""), dialect="excel", strict=True)
    try:
        for row in reader:
            yield reader.line_num, row
    except csv.Error as error:
        raise SpecError(f"malformed sales CSV near line {reader.line_num}") from error
