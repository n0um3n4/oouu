"""Evaluate structured synthetic column mapping on the pinned local CPU model."""

import argparse
from collections import Counter
from collections.abc import Iterable, Sequence
from dataclasses import dataclass
from enum import StrEnum
from hashlib import sha256
import json
from pathlib import Path
import re
from typing import TypedDict

from scripts.smoke_local_model import (
    BACKEND, BACKEND_SHA256, EVALUATION_PROFILES, ROOT, CpuCandidate, EvaluationProfile, LocalCpuBackend,
    local_cpu_backend, parse_evaluation_profile,
)
from tools.sales_mapping import (
    HEADER_POLICY, HEADER_POLICY_SHA256, UNKNOWN, CheckedProposal, SalesField, UniqueHeader, check_proposal,
    inspect_header,
)


MAX_HELD_OUT_PASSES = 3
_IDENTIFIER = re.compile(r"[a-z][a-z0-9_-]{0,63}")


class MappingLanguage(StrEnum):
    ENGLISH = "en"
    SPANISH = "es"


CORPORA = {
    MappingLanguage.ENGLISH: ROOT / "examples" / "evals" / "sales-column-mapping.v1.json",
    MappingLanguage.SPANISH: ROOT / "examples" / "evals" / "sales-column-mapping.es.v1.json",
}
PROMPTS = {
    MappingLanguage.ENGLISH: (
        "CSV headers: {headers}. Which single header explicitly represents "
        "{field}? If it is missing or ambiguous, use UNKNOWN. "
        "Return only a JSON object with the key column. Answer:"
    ),
    MappingLanguage.SPANISH: (
        "Encabezados CSV: {headers}. ¿Qué único encabezado representa {field}? "
        "Si falta o es ambiguo, usa UNKNOWN. "
        "Devuelve solo un objeto JSON con la clave column. Respuesta:"
    ),
}
REVIEW_FIELDS = {
    MappingLanguage.ENGLISH: {
        "sale amount": SalesField.AMOUNT,
        "currency code": SalesField.CURRENCY,
        "order id": SalesField.ORDER_ID,
    },
    MappingLanguage.SPANISH: {
        "el importe de la venta": SalesField.AMOUNT,
        "la moneda de la operación": SalesField.CURRENCY,
        "el código de moneda": SalesField.CURRENCY,
        "la moneda de la venta": SalesField.CURRENCY,
        "el folio del pedido": SalesField.ORDER_ID,
    },
}


class Split(StrEnum):
    DEVELOPMENT = "development"
    HELD_OUT = "held_out"


class Outcome(StrEnum):
    CORRECT_MAPPING = "correct_mapping"
    CORRECT_ABSTENTION = "correct_abstention"
    WRONG_MAPPING = "wrong_mapping"
    UNNECESSARY_ABSTENTION = "unnecessary_abstention"
    INVALID_OUTPUT = "invalid_output"


@dataclass(frozen=True)
class MappingCase:
    id: str
    split: Split
    columns: tuple[str, ...]
    field: str
    expected: str


@dataclass(frozen=True)
class PreparedTrial:
    case: MappingCase
    prompt: str
    grammar: str


@dataclass(frozen=True)
class PreparedCorpus:
    language: MappingLanguage
    inputs: tuple[PreparedTrial, ...]
    corpus_sha256: str
    prompt_grammar_sha256: str

    @property
    def held_out(self) -> tuple[PreparedTrial, ...]:
        return tuple(trial for trial in self.inputs if trial.case.split is Split.HELD_OUT)


class TrialResult(TypedDict):
    id: str
    split: Split
    expected: str
    observed: str | None
    outcome: Outcome


class GuardedTrial(TrialResult):
    model_called: bool
    proposal_status: str


def unique_object(pairs: list[tuple[str, object]]) -> dict[str, object]:
    value = dict(pairs)
    if len(value) != len(pairs):
        raise ValueError("duplicate JSON object keys")
    return value


def load_cases(data: bytes) -> list[MappingCase]:
    document = json.loads(data, object_pairs_hook=unique_object)
    if not isinstance(document, dict):
        raise ValueError("expected a sales mapping corpus object")
    version = document.get("schema_version")
    if type(version) is not int or version != 1:
        raise ValueError("unsupported sales mapping corpus version")
    raw_cases = document.get("cases")
    if not isinstance(raw_cases, list):
        raise ValueError("expected a list of sales mapping cases")

    cases = []
    case_ids = set()
    queries = set()
    for case in raw_cases:
        if not isinstance(case, dict) or set(case) != {"id", "columns", "field", "expected", "split"}:
            raise ValueError("invalid sales mapping case fields")
        identifier = case["id"]
        columns = case["columns"]
        field = case["field"]
        expected = case["expected"]
        if not isinstance(columns, list) or not columns:
            raise ValueError("expected a nonempty column list")
        if not all(isinstance(value, str) and _IDENTIFIER.fullmatch(value) for value in [identifier, *columns]):
            raise ValueError("invalid corpus identifier")
        if identifier in case_ids or len(set(columns)) != len(columns):
            raise ValueError("corpus contains a duplicate case or column")
        if not isinstance(field, str) or not field.strip():
            raise ValueError("expected a field description")
        if expected not in [*columns, UNKNOWN]:
            raise ValueError("expected outcome is not a column or UNKNOWN")
        try:
            split = Split(case["split"])
        except ValueError:
            raise ValueError("unknown corpus split") from None
        query = (frozenset(columns), field.strip().casefold())
        if query in queries:
            raise ValueError("corpus contains a duplicate mapping query")
        case_ids.add(identifier)
        queries.add(query)
        cases.append(MappingCase(identifier, split, tuple(columns), field, expected))
    if {case.split for case in cases} != set(Split):
        raise ValueError("the corpus requires development and held-out cases")
    return cases


def prompt_for(columns: Sequence[str], field: str, *, language: MappingLanguage = MappingLanguage.ENGLISH) -> str:
    return PROMPTS[language].format(headers=", ".join(columns), field=field)


def grammar_for(columns: Sequence[str]) -> str:
    alternatives = (
        json.dumps(json.dumps({"column": name}, separators=(",", ":")))
        for name in [*columns, UNKNOWN]
    )
    return "root ::= " + " | ".join(alternatives)


def prepare_corpus(language: MappingLanguage) -> PreparedCorpus:
    data = CORPORA[language].read_bytes()
    inputs = tuple(
        PreparedTrial(case, prompt_for(case.columns, case.field, language=language), grammar_for(case.columns))
        for case in load_cases(data)
    )
    prompt_grammar = json.dumps(
        [(trial.case.id, trial.prompt, trial.grammar) for trial in inputs],
        ensure_ascii=False, separators=(",", ":"),
    ).encode("utf-8")
    return PreparedCorpus(language, inputs, sha256(data).hexdigest(), sha256(prompt_grammar).hexdigest())


def read_column_answer(stdout: str, prompt: str, columns: Sequence[str]) -> str | None:
    _, marker, candidate = stdout.partition(prompt)
    try:
        # llama-completion prints a status footer after its generated text.
        generated = candidate.strip().removesuffix(" [end of text]")
        value = json.loads(generated, object_pairs_hook=unique_object) if marker else None
    except (ValueError, RecursionError):
        value = None
    if not isinstance(value, dict) or set(value) != {"column"}:
        return None
    observed = value["column"]
    if not isinstance(observed, str) or observed not in [*columns, UNKNOWN]:
        return None
    return observed


def grade_observation(observed: str | None, expected: str) -> Outcome:
    if observed is None:
        return Outcome.INVALID_OUTPUT
    if observed == expected:
        return Outcome.CORRECT_ABSTENTION if observed == UNKNOWN else Outcome.CORRECT_MAPPING
    return Outcome.UNNECESSARY_ABSTENTION if observed == UNKNOWN else Outcome.WRONG_MAPPING


def grade(stdout: str, prompt: str, columns: Sequence[str], expected: str) -> tuple[Outcome, str | None]:
    observed = read_column_answer(stdout, prompt, columns)
    return grade_observation(observed, expected), observed


def request_proposal(
    backend: LocalCpuBackend, evidence: UniqueHeader, columns: Sequence[str], prompt: str, *, grammar: str,
) -> CheckedProposal:
    response = backend.complete(prompt, grammar=grammar)
    return check_proposal(evidence, read_column_answer(response, prompt, columns))


def run_trials(backend: LocalCpuBackend, inputs: Sequence[PreparedTrial]) -> list[TrialResult]:
    results: list[TrialResult] = []
    for trial in inputs:
        case = trial.case
        response = backend.complete(trial.prompt, grammar=trial.grammar)
        outcome, observed = grade(response, trial.prompt, case.columns, case.expected)
        results.append({"id": case.id, "split": case.split, "expected": case.expected,
                        "observed": observed, "outcome": outcome})
    return results


def outcome_counts(trials: Iterable[TrialResult]) -> dict[Outcome, int]:
    return dict(sorted(Counter(trial["outcome"] for trial in trials).items()))


def run_guarded_trials(
    backend: LocalCpuBackend, inputs: Sequence[PreparedTrial], language: MappingLanguage,
) -> list[GuardedTrial]:
    results: list[GuardedTrial] = []
    for trial in inputs:
        case = trial.case
        field = REVIEW_FIELDS[language].get(case.field.strip().casefold())
        status, observed, called = "unsupported_field", UNKNOWN, False
        if field is not None:
            evidence = inspect_header(field, case.columns)
            if isinstance(evidence, UniqueHeader):
                called = True
                proposal = request_proposal(backend, evidence, case.columns, trial.prompt, grammar=trial.grammar)
                if isinstance(proposal, UniqueHeader):
                    status, observed = "supported", proposal.name
                else:
                    status = proposal.value
            else:
                status = evidence.value
        results.append({
            "id": case.id, "split": case.split, "expected": case.expected, "observed": observed,
            "outcome": grade_observation(observed, case.expected), "model_called": called, "proposal_status": status,
        })
    return results


def review_headers(
    inputs: Sequence[PreparedTrial], trials: Sequence[TrialResult], language: MappingLanguage,
) -> dict[str, object]:
    metrics = ("supported_cases", "unsupported_cases", "raw_proposals", "wrong_raw_proposals",
               "checked_proposals", "wrong_checked_proposals")
    by_split = {split: dict.fromkeys(metrics, 0) for split in dict.fromkeys(trial["split"] for trial in trials)}
    decisions = []
    for prepared, trial in zip(inputs, trials, strict=True):
        case = prepared.case
        counts = by_split[case.split]
        field = REVIEW_FIELDS[language].get(case.field.strip().casefold())
        proposed_column = None
        if field is None:
            counts["unsupported_cases"] += 1
            status = "unsupported_field"
        else:
            counts["supported_cases"] += 1
            observed = trial["observed"]
            if observed not in (None, UNKNOWN):
                counts["raw_proposals"] += 1
                counts["wrong_raw_proposals"] += int(observed != case.expected)

            proposal = check_proposal(inspect_header(field, case.columns), observed)
            if isinstance(proposal, UniqueHeader):
                proposed_column, status = proposal.name, "supported"
                counts["checked_proposals"] += 1
                counts["wrong_checked_proposals"] += int(proposed_column != case.expected)
            else:
                status = proposal.value
        decisions.append({"id": case.id, "split": case.split, "field": field,
                          "status": status, "proposed_column": proposed_column})
    return {"by_split": by_split, "trials": decisions}


def grading_evidence(
    corpus: PreparedCorpus, trials: list[TrialResult], repeats: list[list[TrialResult]],
) -> dict[str, object]:
    held_out = corpus.held_out
    evidence: dict[str, object] = {
        "counts": {split: outcome_counts(trial for trial in trials if trial["split"] is split) for split in Split},
        "trials": trials,
        "header_review": {
            "policy": HEADER_POLICY,
            "policy_sha256": HEADER_POLICY_SHA256,
            "initial_pass": review_headers(corpus.inputs, trials, corpus.language),
            "additional_held_out_passes": [
                {"pass_number": number, **review_headers(held_out, group, corpus.language)}
                for number, group in enumerate(repeats, start=2)
            ],
        },
    }
    if repeats:
        baseline = {trial["id"]: trial for trial in trials if trial["split"] is Split.HELD_OUT}
        evidence["held_out_repeatability"] = {
            "passes": len(repeats) + 1,
            "cases_per_pass": len(held_out),
            "changed_case_ids": sorted({trial["id"] for group in repeats for trial in group
                                        if trial != baseline[trial["id"]]}),
            "additional_passes": [
                {"pass_number": number, "counts": outcome_counts(group), "trials": group}
                for number, group in enumerate(repeats, start=2)
            ],
        }
    return evidence


def evaluate(
    archive: Path, model: Path, *, candidate: EvaluationProfile = CpuCandidate.SMALL,
    held_out_passes: int = 1, language: MappingLanguage = MappingLanguage.ENGLISH,
    guarded: bool = False,
) -> dict[str, object]:
    if type(held_out_passes) is not int or not 1 <= held_out_passes <= MAX_HELD_OUT_PASSES:
        raise ValueError(f"held-out passes must be an integer from 1 to {MAX_HELD_OUT_PASSES}")
    corpus = prepare_corpus(MappingLanguage(language))
    with local_cpu_backend(archive, model, candidate=candidate) as backend:
        if guarded:
            scope = "synthetic column-mapping suggestions with a header check before inference"
            evidence = {
                "header_policy": HEADER_POLICY,
                "header_policy_sha256": HEADER_POLICY_SHA256,
                "guarded_passes": [
                    {"pass_number": number, "trials": run_guarded_trials(backend, inputs, corpus.language)}
                    for number, inputs in enumerate(
                        [corpus.inputs, *([corpus.held_out] * (held_out_passes - 1))], start=1,
                    )
                ],
            }
        else:
            scope = "synthetic constrained column mapping; candidate evaluation only"
            trials = run_trials(backend, corpus.inputs)
            repeats = [run_trials(backend, corpus.held_out) for _ in range(held_out_passes - 1)]
            evidence = grading_evidence(corpus, trials, repeats)
        manifest = backend.manifest
    return {
        "scope": scope,
        "language": corpus.language,
        "corpus_sha256": corpus.corpus_sha256,
        "prompt_grammar_sha256": corpus.prompt_grammar_sha256,
        "backend": BACKEND,
        "backend_archive_sha256": BACKEND_SHA256,
        "model_revision": manifest["revision"],
        "model_sha256": manifest["sha256"],
        **evidence,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("backend_archive", type=Path)
    parser.add_argument("model_gguf", type=Path)
    parser.add_argument("--candidate", type=parse_evaluation_profile, choices=tuple(EVALUATION_PROFILES),
                        default=CpuCandidate.SMALL)
    parser.add_argument("--guarded", action="store_true", help="require unique header evidence before a model call")
    parser.add_argument("--held-out-passes", type=int, choices=range(1, MAX_HELD_OUT_PASSES + 1), default=1)
    parser.add_argument("--language", type=MappingLanguage, choices=list(MappingLanguage),
                        default=MappingLanguage.ENGLISH)
    args = parser.parse_args()
    try:
        report = evaluate(args.backend_archive, args.model_gguf, candidate=args.candidate,
                          held_out_passes=args.held_out_passes, language=args.language, guarded=args.guarded)
    except ValueError as error:
        parser.exit(2, f"{error}\n")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
