"""Write a synthetic sales workbook to standard output."""

import argparse
import sys
from io import BytesIO
from typing import Iterable
from xml.sax.saxutils import escape
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

from tools.xlsx_package import (
    CONTENT_TYPES, PACKAGE_RELATIONSHIPS, SHARED_STRINGS, STYLES,
    WORKBOOK, WORKBOOK_RELATIONSHIPS, WORKSHEET,
)

MAIN = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
DOCUMENT_REL = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
PACKAGE_REL = "http://schemas.openxmlformats.org/package/2006/relationships"
CONTENT = "http://schemas.openxmlformats.org/package/2006/content-types"
SPREADSHEET_TYPE = "application/vnd.openxmlformats-officedocument.spreadsheetml"


def fixture_parts() -> dict[str, bytes]:
    return {name: text.encode("utf-8") for name, text in {
        CONTENT_TYPES: f"""<Types xmlns="{CONTENT}">
          <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
          <Default Extension="xml" ContentType="application/xml"/>
          <Override PartName="/{WORKBOOK}" ContentType="{SPREADSHEET_TYPE}.sheet.main+xml"/>
          <Override PartName="/{WORKSHEET}" ContentType="{SPREADSHEET_TYPE}.worksheet+xml"/>
        </Types>""",
        PACKAGE_RELATIONSHIPS: f"""<Relationships xmlns="{PACKAGE_REL}">
          <Relationship Id="rId1" Type="{DOCUMENT_REL}/officeDocument" Target="{WORKBOOK}"/>
        </Relationships>""",
        WORKBOOK: f"""<workbook xmlns="{MAIN}" xmlns:r="{DOCUMENT_REL}">
          <sheets><sheet name="Sales" sheetId="1" r:id="rId1"/></sheets>
        </workbook>""",
        WORKBOOK_RELATIONSHIPS: f"""<Relationships xmlns="{PACKAGE_REL}">
          <Relationship Id="rId1" Type="{DOCUMENT_REL}/worksheet" Target="worksheets/sheet1.xml"/>
        </Relationships>""",
        WORKSHEET: f"""<worksheet xmlns="{MAIN}"><sheetData>
          <row r="1">
            <c r="A1" t="inlineStr"><is><t>order_id</t></is></c>
            <c r="B1" t="inlineStr"><is><t>currency</t></is></c>
            <c r="C1" t="inlineStr"><is><t>amount</t></is></c>
          </row>
          <row r="2">
            <c r="A2" t="inlineStr"><is><t>first</t></is></c>
            <c r="B2" t="inlineStr"><is><t>MXN</t></is></c>
            <c r="C2"><v>0.10</v></c>
          </row>
          <row r="3">
            <c r="A3" t="inlineStr"><is><t>second</t></is></c>
            <c r="B3" t="inlineStr"><is><t>MXN</t></is></c>
            <c r="C3"><v>-0.01</v></c>
          </row>
        </sheetData></worksheet>""",
    }.items()}


def archive_parts(parts: Iterable[tuple[str, bytes]]) -> bytes:
    buffer = BytesIO()
    with ZipFile(buffer, mode="w") as archive:
        for name, content in parts:
            entry = ZipInfo(name)
            entry.compress_type = ZIP_DEFLATED
            archive.writestr(entry, content)
    return buffer.getvalue()


def fixture_workbook(*, cached_formula: bool = False) -> bytes:
    parts = fixture_parts()
    if cached_formula:
        parts[WORKSHEET] = parts[WORKSHEET].replace(b"<v>0.10</v>", b"<f>1/10</f><v>0.10</v>")
    return archive_parts(parts.items())


def add_shared_strings(parts: dict[str, bytes], values: Iterable[str]) -> None:
    items = "".join(f"<si><t>{escape(value)}</t></si>" for value in values)
    _add_workbook_part(parts, SHARED_STRINGS, "sharedStrings", f'<sst xmlns="{MAIN}">{items}</sst>')


def add_styles(parts: dict[str, bytes], *, cell_number_format: int = 0) -> None:
    _add_workbook_part(parts, STYLES, "styles", f'<styleSheet xmlns="{MAIN}">'
                       '<cellStyleXfs><xf numFmtId="0"/></cellStyleXfs>'
                       f'<cellXfs><xf numFmtId="{cell_number_format}" xfId="0"/></cellXfs>'
                       '</styleSheet>')


def _add_workbook_part(parts: dict[str, bytes], name: str, kind: str, contents: str) -> None:
    parts[name] = contents.encode()
    item = f'<Override PartName="/{name}" ContentType="{SPREADSHEET_TYPE}.{kind}+xml"/>'
    parts[CONTENT_TYPES] = parts[CONTENT_TYPES].replace(b"</Types>", item.encode() + b"</Types>")
    link = (f'<Relationship Id="rId{kind}" Type="{DOCUMENT_REL}/{kind}" '
            f'Target="{name.removeprefix("xl/")}"/>')
    parts[WORKBOOK_RELATIONSHIPS] = parts[WORKBOOK_RELATIONSHIPS].replace(
        b"</Relationships>", link.encode() + b"</Relationships>",
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cached-formula", action="store_true", help="generate the unsupported formula example")
    sys.stdout.buffer.write(fixture_workbook(cached_formula=parser.parse_args().cached_formula))
