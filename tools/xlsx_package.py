"""Read allowlisted, bounded XML parts from a synthetic sales workbook snapshot."""

from dataclasses import dataclass
from io import BytesIO
import stat
from xml.etree import ElementTree as ET
from zipfile import BadZipFile, ZIP_DEFLATED, ZIP_STORED, ZipFile, ZipInfo
from zlib import error as DeflateError

from tools.sales_table import MAX_SOURCE_BYTES
from tools.spec_harness import SpecError


CONTENT_TYPES = "[Content_Types].xml"
PACKAGE_RELATIONSHIPS = "_rels/.rels"
WORKBOOK = "xl/workbook.xml"
WORKBOOK_RELATIONSHIPS = "xl/_rels/workbook.xml.rels"
WORKSHEET = "xl/worksheets/sheet1.xml"
SHARED_STRINGS = "xl/sharedStrings.xml"
STYLES = "xl/styles.xml"
REQUIRED_PARTS = frozenset({
    CONTENT_TYPES, PACKAGE_RELATIONSHIPS, WORKBOOK, WORKBOOK_RELATIONSHIPS, WORKSHEET,
})
ALLOWED_PARTS = REQUIRED_PARTS | {
    SHARED_STRINGS, STYLES, "xl/theme/theme1.xml", "docProps/app.xml", "docProps/core.xml",
}
MAX_PART_BYTES = 512 * 1024
MAX_EXPANDED_BYTES = 1024 * 1024
MAX_XML_DEPTH = 32
MAX_XML_ELEMENTS = 16_000
ZIP_FLAGS = 0x080E  # UTF-8 names, data descriptors, and compression level.


@dataclass(frozen=True)
class SalesWorkbookParts:
    names: frozenset[str]
    content_types: ET.Element
    package_relationships: ET.Element
    workbook: ET.Element
    workbook_relationships: ET.Element
    worksheet: ET.Element
    shared_strings: ET.Element | None
    styles: ET.Element | None

    @classmethod
    def from_snapshot(cls, data: bytes) -> "SalesWorkbookParts":
        if len(data) > MAX_SOURCE_BYTES:
            raise SpecError("sales XLSX exceeds the 1 MiB snapshot limit")
        try:
            with ZipFile(BytesIO(data)) as archive:
                members = archive.infolist()
                names = {member.filename for member in members}
                if len(names) != len(members):
                    raise SpecError("sales XLSX contains duplicate ZIP members")
                if not REQUIRED_PARTS <= names <= ALLOWED_PARTS:
                    raise SpecError("sales XLSX contains missing or unsupported package parts")
                if any(
                    member.orig_filename != member.filename
                    or member.flag_bits & ~ZIP_FLAGS
                    or member.compress_type not in (ZIP_STORED, ZIP_DEFLATED)
                    or stat.S_IFMT(member.external_attr >> 16) not in (0, stat.S_IFREG)
                    for member in members
                ):
                    raise SpecError("sales XLSX requires regular, unencrypted ZIP parts")
                if (any(member.file_size > MAX_PART_BYTES for member in members)
                        or sum(member.file_size for member in members) > MAX_EXPANDED_BYTES):
                    raise SpecError("sales XLSX exceeds the expanded XML size limit")
                parts = {member.filename: _read_part(archive, member) for member in members}
        except (BadZipFile, DeflateError, EOFError, NotImplementedError, RuntimeError):
            raise SpecError("sales XLSX requires a valid ZIP archive") from None
        return cls(
            names=frozenset(parts), content_types=parts[CONTENT_TYPES],
            package_relationships=parts[PACKAGE_RELATIONSHIPS], workbook=parts[WORKBOOK],
            workbook_relationships=parts[WORKBOOK_RELATIONSHIPS], worksheet=parts[WORKSHEET],
            shared_strings=parts.get(SHARED_STRINGS), styles=parts.get(STYLES),
        )


def _read_part(archive: ZipFile, member: ZipInfo) -> ET.Element:
    with archive.open(member) as source:
        content = source.read(member.file_size + 1)
    if len(content) != member.file_size:
        raise SpecError("sales XLSX part size differs from the ZIP directory")
    return _parse_xml(content)


class _BoundedTree(ET.TreeBuilder):
    def __init__(self) -> None:
        super().__init__()
        self.depth = 0
        self.elements = 0

    def start(self, tag: str, attrs: dict[str, str]) -> ET.Element:
        self.depth += 1
        self.elements += 1
        if self.depth > MAX_XML_DEPTH or self.elements > MAX_XML_ELEMENTS:
            raise SpecError("sales XLSX exceeds XML nesting or element limits")
        return super().start(tag, attrs)

    def end(self, tag: str) -> ET.Element:
        self.depth -= 1
        return super().end(tag)


def _parse_xml(data: bytes) -> ET.Element:
    try:
        text = data.decode("utf-8-sig")
    except UnicodeDecodeError:
        raise SpecError("sales XLSX XML must use UTF-8") from None
    if "<!DOCTYPE" in text:
        raise SpecError("sales XLSX XML cannot include a document type")
    try:
        return ET.fromstring(text, parser=ET.XMLParser(encoding="utf-8", target=_BoundedTree()))
    except ET.ParseError:
        raise SpecError("sales XLSX contains malformed XML") from None
