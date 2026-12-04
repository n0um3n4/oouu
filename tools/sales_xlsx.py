"""Summarize a single literal sales worksheet with the exact sales policy."""

import re
from typing import Iterator
from xml.etree.ElementTree import Element

from tools.sales_table import SalesSummary, summarize_rows
from tools.spec_harness import SpecError
from tools.xlsx_sheet import MAIN, SalesWorksheet


CONTRACT_ID = "synthetic-sales-xlsx-v1"
MAX_DATA_ROWS = 1_000
_INDEX = re.compile(r"0|[1-9][0-9]{0,4}")


def summarize_sales_xlsx(data: bytes) -> SalesSummary:
    worksheet = SalesWorksheet.from_snapshot(data)
    strings = _shared_strings(worksheet.shared_strings)
    rows = _value_rows(worksheet.sheet, strings, _general_default_style(worksheet.styles))
    return summarize_rows(rows, data, source="sales XLSX", position="row")


def _general_xf(styles: Element, group: str) -> Element | None:
    groups = styles.findall(MAIN + group)
    if len(groups) != 1 or len(groups[0]) == 0:
        return None
    entry = groups[0][0]
    if entry.tag != MAIN + "xf" or entry.get("numFmtId", "0") != "0":
        return None
    return entry


def _general_default_style(styles: Element | None) -> bool:
    if styles is None:
        return True
    if styles.tag != MAIN + "styleSheet":
        raise SpecError("sales XLSX styles must use a SpreadsheetML style sheet")
    if any(item.get("numFmtId") == "0" for item in styles.iter(MAIN + "numFmt")):
        return False
    base = _general_xf(styles, "cellStyleXfs")
    cell = _general_xf(styles, "cellXfs")
    return base is not None and cell is not None and cell.get("xfId", "0") == "0"


def _only_child(parent: Element, name: str) -> Element:
    if len(parent) != 1 or parent[0].tag != MAIN + name:
        raise SpecError("sales XLSX cells require a single literal value")
    return parent[0]


def _text_value(parent: Element, name: str) -> str:
    value = _only_child(parent, name)
    if len(value) or value.text is None:
        raise SpecError("sales XLSX cells require a nonempty scalar value")
    return value.text


def _shared_strings(root: Element | None) -> tuple[str, ...]:
    if root is None:
        return ()
    if root.tag != MAIN + "sst" or any(item.tag != MAIN + "si" for item in root):
        raise SpecError("sales XLSX requires a simple shared string table")
    return tuple(_text_value(item, "t") for item in root)


def _cell_value(
    cell: Element, strings: tuple[str, ...], *, allow_number: bool,
) -> str:
    cell_type = cell.get("t", "n")
    if cell_type == "inlineStr":
        return _text_value(_only_child(cell, "is"), "t")
    if cell_type == "s":
        index = _text_value(cell, "v")
        if _INDEX.fullmatch(index) is None or int(index) >= len(strings):
            raise SpecError("sales XLSX shared string index is invalid")
        return strings[int(index)]
    if cell_type == "n" and allow_number and cell.get("s", "0") == "0":
        return _text_value(cell, "v")
    raise SpecError("sales XLSX requires literal text or general-format decimal amounts")


def _plain_layout(element: Element, style_attribute: str) -> bool:
    return (element.get("hidden", "0") in ("0", "false")
            and element.get(style_attribute, "0") == "0")


def _value_rows(
    sheet: Element, strings: tuple[str, ...], general_numbers: bool,
) -> Iterator[tuple[int, list[str]]]:
    if next(sheet.iter(MAIN + "f"), None) is not None:
        raise SpecError("sales XLSX formula cells are unsupported, including cached values")
    if (sheet.find(MAIN + "mergeCells") is not None
            or any(not _plain_layout(column, "style") for column in sheet.iter(MAIN + "col"))):
        raise SpecError("sales XLSX requires visible, unmerged columns with default style")
    tables = sheet.findall(MAIN + "sheetData")
    if len(tables) != 1 or len(tables[0]) > MAX_DATA_ROWS + 1:
        raise SpecError("sales XLSX requires one table with at most 1,000 data rows")
    for number, row in enumerate(tables[0], start=1):
        if (row.tag != MAIN + "row" or row.get("r") != str(number) or len(row) != 3
                or not _plain_layout(row, "s")):
            raise SpecError("sales XLSX requires contiguous visible rows in columns A through C")
        values = []
        for column, cell in zip("ABC", row, strict=True):
            if (cell.tag != MAIN + "c" or cell.get("r") != f"{column}{number}"
                    or set(cell.attrib) - {"r", "t", "s"}):
                raise SpecError("sales XLSX cell is outside the supported table")
            values.append(_cell_value(
                cell, strings, allow_number=general_numbers and number > 1 and column == "C",
            ))
        yield number, values
