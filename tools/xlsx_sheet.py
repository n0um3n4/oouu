"""Resolve the single visible sales worksheet within a validated XLSX package."""

from dataclasses import dataclass
from xml.etree.ElementTree import Element

from tools.spec_harness import SpecError
from tools.xlsx_package import SHARED_STRINGS, STYLES, WORKBOOK, WORKSHEET, SalesWorkbookParts


SHEET_NAME = "Sales"
MAIN = "{http://schemas.openxmlformats.org/spreadsheetml/2006/main}"
DOCUMENT_REL = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
PACKAGE_REL = "http://schemas.openxmlformats.org/package/2006/relationships"
CONTENT = "{http://schemas.openxmlformats.org/package/2006/content-types}"
SPREADSHEET_TYPE = "application/vnd.openxmlformats-officedocument.spreadsheetml"
PACKAGE_LINKS = {
    f"{DOCUMENT_REL}/officeDocument": WORKBOOK,
    f"{DOCUMENT_REL}/extended-properties": "docProps/app.xml",
    f"{PACKAGE_REL}/metadata/core-properties": "docProps/core.xml",
}
WORKBOOK_LINKS = {
    f"{DOCUMENT_REL}/worksheet": WORKSHEET,
    f"{DOCUMENT_REL}/sharedStrings": SHARED_STRINGS,
    f"{DOCUMENT_REL}/styles": STYLES,
    f"{DOCUMENT_REL}/theme": "xl/theme/theme1.xml",
}


@dataclass(frozen=True)
class SalesWorksheet:
    sheet: Element
    shared_strings: Element | None
    styles: Element | None

    @classmethod
    def from_snapshot(cls, data: bytes) -> "SalesWorksheet":
        parts = SalesWorkbookParts.from_snapshot(data)
        _validate_content_types(parts)
        package_links = _relationships(parts.package_relationships, parts.names, PACKAGE_LINKS)
        if WORKBOOK not in package_links.values():
            raise SpecError("sales XLSX package must link to its workbook")
        workbook_links = _relationships(
            parts.workbook_relationships, parts.names, WORKBOOK_LINKS, prefix="xl/",
        )
        if parts.workbook.tag != MAIN + "workbook" or parts.worksheet.tag != MAIN + "worksheet":
            raise SpecError("sales XLSX requires SpreadsheetML workbook and worksheet parts")
        if parts.workbook.find(MAIN + "externalReferences") is not None:
            raise SpecError("sales XLSX workbook contains external references")
        sheets = parts.workbook.findall(MAIN + "sheets")
        if len(sheets) != 1 or len(sheets[0]) != 1:
            raise SpecError("sales XLSX requires exactly one worksheet")
        sheet = sheets[0][0]
        if (sheet.tag != MAIN + "sheet" or sheet.get("name") != SHEET_NAME
                or sheet.get("state", "visible") != "visible"):
            raise SpecError("sales XLSX requires a visible Sales worksheet")
        if workbook_links.get(sheet.get(f"{{{DOCUMENT_REL}}}id", "")) != WORKSHEET:
            raise SpecError("sales XLSX worksheet link is invalid")
        if (parts.shared_strings is not None) != (SHARED_STRINGS in workbook_links.values()):
            raise SpecError("sales XLSX shared strings require a workbook relationship")
        if (parts.styles is not None) != (STYLES in workbook_links.values()):
            raise SpecError("sales XLSX styles require a workbook relationship")
        return cls(parts.worksheet, parts.shared_strings, parts.styles)


def _validate_content_types(parts: SalesWorkbookParts) -> None:
    if parts.content_types.tag != CONTENT + "Types":
        raise SpecError("sales XLSX requires a content types manifest")
    expected = {WORKBOOK: "sheet.main", WORKSHEET: "worksheet"}
    if parts.shared_strings is not None:
        expected[SHARED_STRINGS] = "sharedStrings"
    if parts.styles is not None:
        expected[STYLES] = "styles"
    declarations = parts.content_types.findall(CONTENT + "Override")
    for name, suffix in expected.items():
        declared = [
            item.get("ContentType") for item in declarations if item.get("PartName") == "/" + name
        ]
        if declared != [f"{SPREADSHEET_TYPE}.{suffix}+xml"]:
            raise SpecError("sales XLSX contains unsupported workbook or worksheet content types")


def _relationships(
    root: Element, names: frozenset[str], permitted: dict[str, str], *, prefix: str = "",
) -> dict[str, str]:
    namespace = f"{{{PACKAGE_REL}}}"
    if root.tag != namespace + "Relationships":
        raise SpecError("sales XLSX relationship manifest is invalid")
    links: dict[str, str] = {}
    for item in root:
        identity = item.get("Id")
        part = permitted.get(item.get("Type", ""))
        if (item.tag != namespace + "Relationship" or not identity or identity in links
                or part is None or part not in names or item.get("TargetMode") not in (None, "Internal")):
            raise SpecError("sales XLSX contains an unsupported or external relationship")
        if item.get("Target") not in (part.removeprefix(prefix), "/" + part):
            raise SpecError("sales XLSX relationship target is outside the supported package")
        links[identity] = part
    return links
