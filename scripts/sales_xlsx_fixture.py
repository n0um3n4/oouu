"""Generate a small synthetic XLSX package for worker tests."""

from io import BytesIO
from typing import Iterable
from xml.sax.saxutils import escape
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

from tools.xlsx_package import (
    CONTENT_TYPES, PACKAGE_RELATIONSHIPS, SHARED_STRINGS, WORKBOOK, WORKBOOK_RELATIONSHIPS, WORKSHEET,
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


def add_shared_strings(parts: dict[str, bytes], values: Iterable[str]) -> None:
    items = "".join(f"<si><t>{escape(value)}</t></si>" for value in values)
    parts[SHARED_STRINGS] = f'<sst xmlns="{MAIN}">{items}</sst>'.encode()
    item = f'<Override PartName="/{SHARED_STRINGS}" ContentType="{SPREADSHEET_TYPE}.sharedStrings+xml"/>'
    parts[CONTENT_TYPES] = parts[CONTENT_TYPES].replace(b"</Types>", item.encode() + b"</Types>")
    link = f'<Relationship Id="rIdStrings" Type="{DOCUMENT_REL}/sharedStrings" Target="sharedStrings.xml"/>'
    parts[WORKBOOK_RELATIONSHIPS] = parts[WORKBOOK_RELATIONSHIPS].replace(
        b"</Relationships>", link.encode() + b"</Relationships>",
    )
