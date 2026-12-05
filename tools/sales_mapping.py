"""Check sales column proposals against a versioned header vocabulary."""

from collections.abc import Sequence
from dataclasses import dataclass
from enum import StrEnum
import json
from pathlib import Path


HEADER_POLICY = "sales-header-evidence-v1"
UNKNOWN = "UNKNOWN"


class SalesField(StrEnum):
    ORDER_ID = "order_id"
    CURRENCY = "currency"
    AMOUNT = "amount"


_HEADER_ALIASES = json.loads(Path(__file__).with_name(f"{HEADER_POLICY}.json").read_text(encoding="utf-8"))


@dataclass(frozen=True)
class UniqueHeader:
    name: str


class HeaderIssue(StrEnum):
    MISSING = "missing_header"
    AMBIGUOUS = "ambiguous_headers"


class ProposalIssue(StrEnum):
    INVALID_OUTPUT = "invalid_output"
    MODEL_ABSTAINED = "model_abstained"
    DISAGREEMENT = "model_header_disagreement"


type HeaderEvidence = UniqueHeader | HeaderIssue
type CheckedProposal = UniqueHeader | HeaderIssue | ProposalIssue


def inspect_header(field: SalesField, columns: Sequence[str]) -> HeaderEvidence:
    """Resolve a field from the exact normalized header names in the recipe."""
    aliases = _HEADER_ALIASES[field]
    matches = [column for column in columns if column in aliases]
    if not matches:
        return HeaderIssue.MISSING
    if len(matches) != 1:
        return HeaderIssue.AMBIGUOUS
    return UniqueHeader(matches[0])


def check_proposal(evidence: HeaderEvidence, observed: str | None) -> CheckedProposal:
    """Offer a model suggestion only when it agrees with the header evidence."""
    if isinstance(evidence, HeaderIssue):
        return evidence
    if observed is None:
        return ProposalIssue.INVALID_OUTPUT
    if observed == UNKNOWN:
        return ProposalIssue.MODEL_ABSTAINED
    if observed != evidence.name:
        return ProposalIssue.DISAGREEMENT
    return evidence
