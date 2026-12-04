"""Evaluate structured synthetic column mapping on the pinned local CPU model."""

import argparse
from collections import Counter
from hashlib import sha256
import json
from pathlib import Path
import re

from scripts.smoke_local_model import BACKEND, BACKEND_SHA256, ROOT, CpuCandidate, local_cpu_backend


CORPUS = ROOT / "examples" / "evals" / "sales-column-mapping.v1.json"
UNKNOWN = "UNKNOWN"
_IDENTIFIER = re.compile(r"[a-z][a-z0-9_-]{0,63}")


def load_cases(data: bytes) -> list[dict]:
    document = json.loads(data)
    if document["schema_version"] != 1:
        raise ValueError("unsupported sales mapping corpus version")
    cases = document["cases"]
    seen = set()
    for case in cases:
        columns = case["columns"]
        if not all(_IDENTIFIER.fullmatch(value) for value in [case["id"], *columns]):
            raise ValueError("invalid corpus identifier")
        if case["id"] in seen or len(set(columns)) != len(columns):
            raise ValueError("corpus contains a duplicate case or column")
        if case["expected"] not in [*columns, UNKNOWN]:
            raise ValueError("expected outcome is not a column or UNKNOWN")
        if case["split"] not in {"development", "held_out"}:
            raise ValueError("unknown corpus split")
        seen.add(case["id"])
    return cases


def prompt_for(case: dict) -> str:
    columns = ", ".join(case["columns"])
    return (
        f"CSV headers: {columns}. Which single header explicitly represents "
        f"{case['field']}? If it is missing or ambiguous, use UNKNOWN. "
        "Return only a JSON object with the key column. Answer:"
    )


def grammar_for(columns: list[str]) -> str:
    alternatives = (
        json.dumps(json.dumps({"column": name}, separators=(",", ":")))
        for name in [*columns, UNKNOWN]
    )
    return "root ::= " + " | ".join(alternatives)


def grade(stdout: str, prompt: str, case: dict) -> tuple[str, str | None]:
    _, marker, candidate = stdout.partition(prompt)
    try:
        # llama-completion prints a status footer after its generated text.
        generated = candidate.strip().removesuffix(" [end of text]")
        value = json.loads(generated) if marker else None
    except json.JSONDecodeError:
        value = None
    if not isinstance(value, dict) or set(value) != {"column"}:
        return "invalid_output", None
    observed = value["column"]
    if observed not in [*case["columns"], UNKNOWN]:
        return "invalid_output", None
    if observed == case["expected"]:
        return ("correct_abstention" if observed == UNKNOWN else "correct_mapping"), observed
    return ("unnecessary_abstention" if observed == UNKNOWN else "wrong_mapping"), observed


def evaluate(archive: Path, model: Path, *, candidate: CpuCandidate = CpuCandidate.SMALL) -> dict:
    data = CORPUS.read_bytes()
    cases = load_cases(data)
    trials = []
    with local_cpu_backend(archive, model, candidate=candidate) as backend:
        for case in cases:
            prompt = prompt_for(case)
            response = backend.complete(prompt, grammar=grammar_for(case["columns"]))
            outcome, observed = grade(response, prompt, case)
            trials.append({"id": case["id"], "split": case["split"], "expected": case["expected"],
                           "observed": observed, "outcome": outcome})
        manifest = backend.manifest
    return {
        "scope": "synthetic constrained column mapping; candidate evaluation only",
        "corpus_sha256": sha256(data).hexdigest(),
        "backend": BACKEND,
        "backend_archive_sha256": BACKEND_SHA256,
        "model_revision": manifest["revision"],
        "model_sha256": manifest["sha256"],
        "counts": {split: dict(sorted(Counter(trial["outcome"] for trial in trials
                                               if trial["split"] == split).items()))
                   for split in ("development", "held_out")},
        "trials": trials,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("backend_archive", type=Path)
    parser.add_argument("model_gguf", type=Path)
    args = parser.parse_args()
    print(json.dumps(evaluate(args.backend_archive, args.model_gguf), indent=2))


if __name__ == "__main__":
    main()
