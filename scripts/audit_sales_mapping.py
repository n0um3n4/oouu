"""Audit saved synthetic column-mapping benchmarks without running a model."""

import argparse
from collections.abc import Sequence
from enum import StrEnum
from hashlib import sha256
import json
import os
from pathlib import Path
import stat
import sys
from typing import Never, TypedDict

from scripts.benchmark_sales_mapping import benchmark_conditions
from scripts.evaluate_sales_mapping import (
    MAX_HELD_OUT_PASSES, MappingLanguage, Outcome, PreparedTrial, Split, TrialResult, grade_observation,
    grading_evidence, outcome_counts, prepare_corpus, unique_object,
)
from scripts.smoke_local_model import (
    BACKEND, BACKEND_SHA256, EVALUATION_PROFILES, CpuCandidate, EvaluationProfile, read_evaluation_manifest,
)
from tools.sales_mapping import UNKNOWN


MAX_REPORT_BYTES = 128 * 1024


class EvidenceStatus(StrEnum):
    CONSISTENT = "consistent"
    INCOMPLETE = "incomplete"


class BenchmarkIdentity(TypedDict):
    cpu_candidate: EvaluationProfile
    language: MappingLanguage


class HeldOutPassAudit(TypedDict):
    pass_number: int
    cases: int
    counts: dict[Outcome, int]
    guessed_on_abstention: list[str]


class BenchmarkAudit(BenchmarkIdentity):
    schema_version: int
    status: EvidenceStatus
    qualification: str
    report_sha256: str
    missing_evidence: list[str]
    held_out: list[HeldOutPassAudit]


class MatrixAudit(TypedDict):
    schema_version: int
    status: EvidenceStatus
    required_held_out_passes: int
    missing_benchmarks: list[BenchmarkIdentity]
    short_benchmarks: list[BenchmarkIdentity]
    benchmarks: list[BenchmarkAudit]


def record(value: object, label: str) -> dict:
    if not isinstance(value, dict):
        raise ValueError(f"expected an object for {label}")
    return value


def require_equal(actual: object, expected: object, label: str) -> None:
    # JSON comparison keeps booleans, integers and decimals distinct.
    if json.dumps(actual, sort_keys=True) != json.dumps(expected, sort_keys=True):
        raise ValueError(f"{label} differs from the pinned benchmark evidence")


def check_recorded_field(
    source: dict, field: str, expected: object, missing: list[str], *, prefix: str = "",
) -> None:
    label = prefix + field
    if field in source:
        require_equal(source[field], expected, label)
    else:
        missing.append(label)


def reject_nonfinite(_: str) -> Never:
    raise ValueError("benchmark JSON contains a nonfinite number")


def match_candidate(evaluation: dict) -> EvaluationProfile:
    for profile in EVALUATION_PROFILES.values():
        manifest = read_evaluation_manifest(profile)
        if (evaluation.get("model_revision"), evaluation.get("model_sha256")) == (
            manifest["revision"], manifest["sha256"],
        ):
            return profile
    raise ValueError("benchmark model identity does not match a pinned candidate or comparison")


def check_trials(value: object, inputs: Sequence[PreparedTrial]) -> list[TrialResult]:
    if not isinstance(value, list) or len(value) != len(inputs):
        raise ValueError("trial count differs from the pinned corpus split")
    trials = []
    for entry, prepared in zip(value, inputs, strict=True):
        case = prepared.case
        observed = record(entry, "trial").get("observed")
        if observed is not None and (not isinstance(observed, str) or observed not in (*case.columns, UNKNOWN)):
            raise ValueError(f"trial {case.id} observed an unsupported answer")
        trial: TrialResult = {
            "id": case.id, "split": case.split, "expected": case.expected,
            "observed": observed, "outcome": grade_observation(observed, case.expected),
        }
        require_equal(entry, trial, f"trial {case.id}")
        trials.append(trial)
    return trials


def check_repeats(evaluation: dict, reserved: Sequence[PreparedTrial]) -> list[list[TrialResult]]:
    if "held_out_repeatability" not in evaluation:
        return []
    section = record(evaluation["held_out_repeatability"], "repeatability")
    passes = section.get("additional_passes")
    if not isinstance(passes, list) or not 1 <= len(passes) < MAX_HELD_OUT_PASSES:
        raise ValueError("incorrect number of additional held-out passes")
    return [check_trials(record(group, "held-out pass").get("trials"), reserved) for group in passes]


def check_header_review(evaluation: dict, expected: dict, missing: list[str]) -> None:
    if "header_review" not in evaluation:
        missing.append("header_review")
        return
    actual = record(evaluation["header_review"], "header review")
    if "policy_sha256" not in actual:
        missing.append("header_review.policy_sha256")
        expected = {key: value for key, value in expected.items() if key != "policy_sha256"}
    require_equal(actual, expected, "header review")


def check_measurements(benchmark: dict) -> None:
    measurements = record(benchmark.get("measurements"), "benchmark measurements")
    for key, minimum in (("elapsed_ms", 0), ("max_waited_child_rss_kib", 1)):
        value = measurements.get(key)
        if type(value) is not int or value < minimum:
            raise ValueError(f"benchmark requires a valid {key} measurement")


def audit_benchmark(data: bytes) -> BenchmarkAudit:
    if len(data) > MAX_REPORT_BYTES:
        raise ValueError("benchmark report exceeds 128 KiB")
    benchmark = record(json.loads(data, object_pairs_hook=unique_object, parse_constant=reject_nonfinite), "benchmark")
    require_equal(benchmark.get("schema_version"), 1, "benchmark version")
    require_equal(benchmark.get("qualification"), "candidate", "qualification")
    host = record(benchmark.get("host"), "benchmark host")
    require_equal((host.get("os"), host.get("architecture")), ("Linux", "x86_64"), "host")
    check_measurements(benchmark)
    evaluation = record(benchmark.get("evaluation"), "evaluation")
    require_equal(evaluation.get("backend"), BACKEND, "backend")
    require_equal(evaluation.get("backend_archive_sha256"), BACKEND_SHA256, "backend archive digest")

    missing = []
    profile = match_candidate(evaluation)
    check_recorded_field(benchmark, "cpu_candidate", profile, missing)
    language = evaluation.get("language", MappingLanguage.ENGLISH)
    if language not in tuple(MappingLanguage):
        raise ValueError("unknown benchmark language")
    check_recorded_field(evaluation, "language", language, missing)
    corpus = prepare_corpus(MappingLanguage(language))
    require_equal(evaluation.get("corpus_sha256"), corpus.corpus_sha256, "corpus digest")
    check_recorded_field(evaluation, "prompt_grammar_sha256", corpus.prompt_grammar_sha256, missing)

    trials = check_trials(evaluation.get("trials"), corpus.inputs)
    repeats = check_repeats(evaluation, corpus.held_out)
    conditions = record(benchmark.get("conditions"), "benchmark conditions")
    for field, expected in benchmark_conditions(len(repeats) + 1).items():
        check_recorded_field(conditions, field, expected, missing, prefix="conditions.")
    rebuilt = grading_evidence(corpus, trials, repeats)
    require_equal(evaluation.get("counts"), rebuilt["counts"], "outcome counts")
    require_equal(evaluation.get("held_out_repeatability"), rebuilt.get("held_out_repeatability"), "repeatability")
    check_header_review(evaluation, rebuilt["header_review"], missing)

    reserved = [trial for trial in trials if trial["split"] is Split.HELD_OUT]
    return {
        "schema_version": 1,
        "status": EvidenceStatus.INCOMPLETE if missing else EvidenceStatus.CONSISTENT,
        "qualification": "candidate",
        "report_sha256": sha256(data).hexdigest(),
        "cpu_candidate": profile,
        "language": corpus.language,
        "missing_evidence": sorted(missing),
        "held_out": [
            {
                "pass_number": number,
                "cases": len(group),
                "counts": outcome_counts(group),
                "guessed_on_abstention": [
                    trial["id"] for trial in group
                    if trial["expected"] == UNKNOWN and trial["observed"] not in (None, UNKNOWN)
                ],
            }
            for number, group in enumerate([reserved, *repeats], start=1)
        ],
    }


def audit_matrix(paths: Sequence[Path]) -> MatrixAudit:
    if len(paths) > len(CpuCandidate):
        raise ValueError(f"expected at most {len(CpuCandidate)} benchmark files")

    reports: dict[CpuCandidate, BenchmarkAudit] = {}
    for path in paths:
        # Open before checking the descriptor, and avoid blocking on named pipes.
        with open(
            path, "rb", opener=lambda name, flags: os.open(name, flags | getattr(os, "O_NONBLOCK", 0)),
        ) as source:
            if not stat.S_ISREG(os.fstat(source.fileno()).st_mode):
                raise ValueError(f"{path} must be a regular benchmark file")
            try:
                audit = audit_benchmark(source.read(MAX_REPORT_BYTES + 1))
            except (ValueError, RecursionError) as error:
                raise ValueError(f"{path}: {error}") from error
        candidate = audit["cpu_candidate"]
        if not isinstance(candidate, CpuCandidate):
            raise ValueError(f"{path}: the catalog matrix requires a download candidate")
        if audit["language"] is not MappingLanguage.ENGLISH:
            raise ValueError(f"{path}: the release matrix requires an English benchmark")
        if candidate in reports:
            raise ValueError(f"duplicate benchmark for {candidate} ({MappingLanguage.ENGLISH})")
        reports[candidate] = audit

    missing: list[BenchmarkIdentity] = []
    short: list[BenchmarkIdentity] = []
    benchmarks: list[BenchmarkAudit] = []
    for candidate in CpuCandidate:
        identity: BenchmarkIdentity = {"cpu_candidate": candidate, "language": MappingLanguage.ENGLISH}
        evidence = reports.get(candidate)
        if evidence is None:
            missing.append(identity)
        else:
            benchmarks.append(evidence)
            if len(evidence["held_out"]) < MAX_HELD_OUT_PASSES:
                short.append(identity)
    incomplete = bool(missing or short) or any(row["status"] is EvidenceStatus.INCOMPLETE for row in benchmarks)
    return {
        "schema_version": 1,
        "status": EvidenceStatus.INCOMPLETE if incomplete else EvidenceStatus.CONSISTENT,
        "required_held_out_passes": MAX_HELD_OUT_PASSES,
        "missing_benchmarks": missing,
        "short_benchmarks": short,
        "benchmarks": benchmarks,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--matrix", type=Path, nargs="+", metavar="REPORT",
        help="check the English release matrix from saved files (default: one report from stdin)",
    )
    args = parser.parse_args()
    try:
        audit = (audit_benchmark(sys.stdin.buffer.read(MAX_REPORT_BYTES + 1))
                 if args.matrix is None else audit_matrix(args.matrix))
    except (ValueError, OSError, RecursionError) as error:
        parser.exit(2, f"{error}\n")
    print(json.dumps(audit, indent=2))
    if audit["status"] is EvidenceStatus.INCOMPLETE:
        parser.exit(1)


if __name__ == "__main__":
    main()
