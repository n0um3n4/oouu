"""Build the deterministic report and draft for the reviewed sales fixture."""

from dataclasses import dataclass
from hashlib import sha256

from tools.sales_csv import CONTRACT_ID, CURRENCY, SalesSummary, summarize_sales


_EXPECTED_TOTAL = "10.00"
_EXPECTED_SOURCE = "c69f191b7fd6d08b13c9558be6ed59c21b1e9906b766b7658c7e6a8ca0d53b61"


@dataclass(frozen=True)
class VerifiedSalesReport:
    summary: SalesSummary
    body: str

    @classmethod
    def from_snapshot(cls, data: bytes) -> "VerifiedSalesReport":
        summary = summarize_sales(data)
        if summary.total != _EXPECTED_TOTAL:
            raise AssertionError("fixture total changed unexpectedly")
        if summary.source_sha256 != _EXPECTED_SOURCE:
            raise AssertionError("sales fixture does not match the reviewed snapshot")

        source_lines = ", ".join(str(line) for line in summary.source_lines)
        body = (
            "Synthetic sales report\n"
            f"Total: {CURRENCY} {summary.total}\n"
            f"Rows: {len(summary.source_lines)}\n"
            f"Source: sales.fixture.csv, lines {source_lines}\n"
            f"Source SHA-256: {summary.source_sha256}\n"
            f"CSV contract: {CONTRACT_ID}\n"
        )
        return cls(summary, body)


@dataclass(frozen=True)
class EmailDraft:
    recipient: str
    subject: str
    body: str
    report_body_sha256: str
    state: str


def draft_sales_email(report: VerifiedSalesReport) -> EmailDraft:
    """Use the verified report verbatim in a fixed synthetic preview."""
    return EmailDraft(
        recipient="sales-preview@example.invalid",
        subject="Synthetic sales report",
        body=report.body,
        report_body_sha256=sha256(report.body.encode("utf-8")).hexdigest(),
        state="DRAFT",
    )
