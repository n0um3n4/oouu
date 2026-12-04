"""Confirm a local candidate's mapping proposal before running the sales fixture."""

import argparse
from dataclasses import dataclass
import json
from pathlib import Path
import subprocess
import sys
from typing import Callable

from scripts.evaluate_sales_mapping import grade, grammar_for, prompt_for
from scripts.smoke_local_model import ROOT, local_cpu_backend
from tools.sales_csv import HEADER


@dataclass(frozen=True)
class ConfirmedMapping:
    proposed_column: str | None
    selected_column: str
    model_revision: str

    @classmethod
    def from_operator(
        cls, proposal: str | None, selected: str, model_revision: str
    ) -> "ConfirmedMapping":
        if selected.strip() != "amount":
            raise ValueError("choose the supported amount column to run the fixture")
        return cls(proposal, "amount", model_revision)


def guided_preview(
    archive: Path,
    model: Path,
    driver: Path,
    ask: Callable[[str], str],
) -> dict[str, object]:
    case = {"columns": HEADER, "field": "sale amount", "expected": "amount"}
    prompt = prompt_for(case)
    with local_cpu_backend(archive, model) as backend:
        raw = backend.complete(prompt, grammar=grammar_for(HEADER))
        _, proposal = grade(raw, prompt, case)
        revision = str(backend.manifest["revision"])
    displayed = proposal if proposal is not None else "unavailable"
    selected = ask(f"Candidate proposal: {displayed}. Type the column to confirm, or leave blank: ")
    decision = ConfirmedMapping.from_operator(proposal, selected, revision)
    result = subprocess.run(
        [str(driver.resolve()), "confirmed", sys.executable, decision.selected_column],
        cwd=ROOT, capture_output=True, text=True, timeout=70, check=True,
    )
    return {
        "mapping_review": {
            "proposed_column": decision.proposed_column,
            "confirmed_column": decision.selected_column,
            "model_revision": decision.model_revision,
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
