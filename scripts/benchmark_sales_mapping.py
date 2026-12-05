"""Measure the pinned synthetic CPU candidate in a fresh Linux process."""

import argparse
import json
import os
from pathlib import Path
import platform
import socket
from time import perf_counter_ns

from scripts.evaluate_sales_mapping import MAX_HELD_OUT_PASSES, MappingLanguage, evaluate
from scripts.smoke_local_model import (
    COMPLETION_TIMEOUT_SECONDS,
    CONTEXT_TOKENS,
    EVALUATION_PROFILES,
    GENERATION_LIMIT,
    MAX_COMPLETION_BYTES,
    MAX_DIAGNOSTIC_BYTES,
    THREADS,
    CpuCandidate,
    EvaluationProfile,
)


def benchmark_conditions(held_out_passes: int) -> dict[str, object]:
    return {
        "network_interfaces": ["lo"],
        "completion_network_namespace": "private",
        "process_per_case": True,
        "held_out_passes": held_out_passes,
        "context_tokens": CONTEXT_TOKENS,
        "generation_limit": GENERATION_LIMIT,
        "threads": THREADS,
        "completion_timeout_seconds": COMPLETION_TIMEOUT_SECONDS,
        "stdout_limit_bytes": MAX_COMPLETION_BYTES,
        "stderr_limit_bytes": MAX_DIAGNOSTIC_BYTES,
        "gpu_layers": 0,
        "temperature": 0,
    }


def benchmark(
    archive: Path, model: Path, *, candidate: EvaluationProfile = CpuCandidate.SMALL,
    held_out_passes: int = 1, language: MappingLanguage = MappingLanguage.ENGLISH,
) -> dict:
    system = platform.uname()
    if (system.system, system.machine) != ("Linux", "x86_64"):
        raise ValueError("the CPU candidate benchmark requires Linux x86_64")

    from resource import RUSAGE_CHILDREN, getrusage

    interfaces = sorted(name for _, name in socket.if_nameindex())
    if interfaces != ["lo"]:
        raise ValueError("run the benchmark in a network namespace with only loopback")
    if getrusage(RUSAGE_CHILDREN).ru_maxrss != 0:
        raise ValueError("run the benchmark in a fresh process without previous children")

    start = perf_counter_ns()
    evaluation = evaluate(archive, model, candidate=candidate, held_out_passes=held_out_passes, language=language)
    elapsed = perf_counter_ns() - start
    peak_child_kib = getrusage(RUSAGE_CHILDREN).ru_maxrss
    if peak_child_kib <= 0:
        raise ValueError("the benchmark did not measure a completed child process")

    return {
        "schema_version": 1,
        "scope": "synthetic Linux CPU column-mapping candidate",
        "qualification": "candidate",
        "cpu_candidate": candidate.value,
        "host": {
            "os": system.system,
            "architecture": system.machine,
            "kernel_release": system.release,
            "logical_cpus_available": len(os.sched_getaffinity(0)),
        },
        "conditions": benchmark_conditions(held_out_passes),
        "measurements": {
            "elapsed_ms": elapsed // 1_000_000,
            "max_waited_child_rss_kib": peak_child_kib,
        },
        "evaluation": evaluation,
    }


def evaluation_profile(name: str) -> EvaluationProfile:
    profile = EVALUATION_PROFILES.get(name)
    if profile is None:
        raise argparse.ArgumentTypeError(f"choose a pinned profile from {', '.join(EVALUATION_PROFILES)}")
    return profile


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("backend_archive", type=Path)
    parser.add_argument("model_gguf", type=Path)
    parser.add_argument(
        "--candidate", type=evaluation_profile, choices=tuple(EVALUATION_PROFILES),
        default=os.environ.get("OOUU_MODEL_CANDIDATE", CpuCandidate.SMALL.value),
    )
    parser.add_argument(
        "--held-out-passes", type=int, choices=range(1, MAX_HELD_OUT_PASSES + 1),
        default=os.environ.get("OOUU_MODEL_HELD_OUT_PASSES", "1"),
    )
    parser.add_argument(
        "--language", type=MappingLanguage, choices=list(MappingLanguage),
        default=os.environ.get("OOUU_MODEL_EVAL_LANGUAGE", MappingLanguage.ENGLISH),
    )
    args = parser.parse_args()
    try:
        result = benchmark(args.backend_archive, args.model_gguf, candidate=args.candidate,
                           held_out_passes=args.held_out_passes, language=args.language)
    except ValueError as error:
        parser.exit(2, f"{error}\n")
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
