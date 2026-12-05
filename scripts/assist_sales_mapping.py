"""Confirm a local candidate's mapping proposal before running the sales fixture."""

import argparse
from dataclasses import dataclass
import json
from pathlib import Path
import subprocess
import sys
from typing import Callable

from scripts.evaluate_sales_mapping import grammar_for, prompt_for, read_column_answer
from scripts.smoke_local_model import ROOT, local_cpu_backend
from tools.sales_csv import HEADER
from tools.sales_mapping import HEADER_POLICY, SalesField, UniqueHeader, check_proposal, inspect_header


@dataclass(frozen=True)
class ConfirmedMapping:
    selected_column: str

    @classmethod
    def from_operator(cls, evidence: UniqueHeader, selected: str) -> "ConfirmedMapping":
        if selected.strip() != evidence.name:
            raise ValueError("choose the supported amount column to run the fixture")
        return cls(evidence.name)


def guided_preview(
    archive: Path,
    model: Path,
    driver: Path,
    ask: Callable[[str], str],
) -> dict[str, object]:
    evidence = inspect_header(SalesField.AMOUNT, HEADER)
    if not isinstance(evidence, UniqueHeader) or evidence.name != SalesField.AMOUNT:
        raise ValueError("the guided fixture requires a unique amount header")
    prompt = prompt_for(HEADER, "sale amount")
    with local_cpu_backend(archive, model) as backend:
        raw = backend.complete(prompt, grammar=grammar_for(HEADER))
        proposal = check_proposal(evidence, read_column_answer(raw, prompt, HEADER))
        revision = str(backend.manifest["revision"])
    if isinstance(proposal, UniqueHeader):
        proposed_column, status = proposal.name, "supported"
        review_prompt = f"The candidate proposed {proposal.name}."
    else:
        proposed_column, status = None, proposal.value
        review_prompt = f"The candidate proposal is unavailable. The supported header is {evidence.name}."
    selected = ask(f"{review_prompt} Type the column to confirm, or leave blank. ")
    decision = ConfirmedMapping.from_operator(evidence, selected)
    result = subprocess.run(
        [str(driver.resolve()), "confirmed", sys.executable, decision.selected_column],
        cwd=ROOT, capture_output=True, text=True, timeout=70, check=True,
    )
    return {
        "mapping_review": {
            "proposed_column": proposed_column,
            "proposal_status": status,
            "header_policy": HEADER_POLICY,
            "confirmed_column": decision.selected_column,
            "model_revision": revision,
        },
        "preview": json.loads(result.stdout),
    }


def ask_operator(prompt: str) -> str:
    print(prompt, end="", file=sys.stderr, flush=True)
    return sys.stdin.readline()


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("backend_archive", type=Path)
    parser.add_argument("model_gguf", type=Path)
    parser.add_argument("--driver", type=Path, default=ROOT / "target" / "debug" / "sales_fixture")
    args = parser.parse_args()
    try:
        result = guided_preview(args.backend_archive, args.model_gguf, args.driver, ask_operator)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        parser.exit(1, f"{error}\n")
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
