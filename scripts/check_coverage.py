#!/usr/bin/env python3
"""Enforce independent line and branch thresholds for declared components."""

import argparse
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
WORKER_FILES = (
    "scripts/demo.py", "tools/sales_csv.py", "tools/sales_preview.py", "tools/sales_source.py",
    "tools/sales_table.py", "tools/sales_xlsx.py", "tools/xlsx_package.py", "tools/xlsx_sheet.py",
)


def coverage_summary(
    report: dict, paths: tuple[str, ...], scope: str, minimum_lines: int, minimum_branches: int,
) -> dict:
    files = [(key.replace("\\", "/"), value["summary"]) for key, value in report["files"].items()]
    summaries = []
    for path in paths:
        matches = [value for key, value in files if key == path or key.endswith("/" + path)]
        if len(matches) != 1:
            raise AssertionError(f"coverage report must include exactly one {path}")
        summaries.append(matches[0])
    counts = ("num_statements", "covered_lines", "num_branches", "covered_branches")
    summary = {key: sum(item[key] for item in summaries) for key in counts}
    if not report["meta"].get("branch_coverage") or not summary["num_branches"]:
        raise AssertionError(f"branch measurement is required for {scope}")
    if not summary["num_statements"]:
        raise AssertionError(f"line measurement is required for {scope}")
    lines = 100 * summary["covered_lines"] / summary["num_statements"]
    branches = 100 * summary["covered_branches"] / summary["num_branches"]
    if lines < minimum_lines or branches < minimum_branches:
        raise AssertionError(
            f"{scope} coverage gate failed. Lines {lines:.2f}% (minimum {minimum_lines}%), "
            f"branches {branches:.2f}% (minimum {minimum_branches}%)."
        )
    return {"scope": scope, "statements": summary["num_statements"],
            "covered_statements": summary["covered_lines"], "branches": summary["num_branches"],
            "covered_branches": summary["covered_branches"],
            "line_percent": round(lines, 2), "branch_percent": round(branches, 2)}


def rust_coverage(report: dict, minimum: dict) -> list[dict]:
    if report.get("type") != "llvm.coverage.json.export" or len(report.get("data", [])) != 1:
        raise AssertionError("expected one LLVM coverage export")
    files = report["data"][0]["files"]
    results = []
    for crate in ("core", "api"):
        summaries = [entry["summary"] for entry in files
                     if f"/crates/{crate}/src/" in "/" + entry["filename"].replace("\\", "/").lstrip("/")]
        if not summaries:
            raise AssertionError(f"coverage report is missing the {crate} crate")
        scope = {"crate": f"oouu-{crate}"}
        for metric, threshold in (("lines", "line_percent"), ("branches", "branch_percent")):
            count = sum(summary[metric]["count"] for summary in summaries)
            covered = sum(summary[metric]["covered"] for summary in summaries)
            if not 0 <= covered <= count or count == 0:
                raise AssertionError(f"valid {metric} measurement is required for {crate}")
            if covered * 100 < minimum[threshold] * count:
                raise AssertionError(
                    f"Rust {crate} {metric} coverage gate failed: {covered}/{count}, "
                    f"minimum {minimum[threshold]}%"
                )
            scope[metric] = {"covered": covered, "count": count,
                             "percent": round(100 * covered / count, 2)}
        results.append(scope)
    return results


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixture-worker", type=Path, metavar="REPORT")
    parser.add_argument("--rust-branches", type=Path, metavar="REPORT")
    args = parser.parse_args()
    quality = ROOT / "quality"
    gates = json.loads((quality / "gates.json").read_text(encoding="utf-8"))
    if args.fixture_worker is not None:
        report = json.loads(args.fixture_worker.read_text(encoding="utf-8"))
        minimum = gates["runtime"]["python"]
        results = [
            coverage_summary(report, paths, scope, minimum["line_percent"], minimum["branch_percent"])
            for paths, scope in (
                (WORKER_FILES, "synthetic sales worker"),
                (("scripts/assist_sales_mapping.py", "tools/sales_mapping.py"), "guided sales mapping"),
                (("scripts/audit_sales_mapping.py",), "column-mapping evidence audit"),
                (("scripts/model_transfer.py",), "pinned model transfer"),
                (("scripts/download_model.py",), "verified model storage"),
                (("scripts/model_storage.py",), "model storage setup"),
                (("scripts/package_release.py",), "signed release preparation"),
                (("scripts/serve_packaged_models.py",), "packaged model downloader"),
                (("scripts/build_preview_core.py", "scripts/check_fixture_container.py",
                  "scripts/check_preview_compose.py", "scripts/launch_preview.py", "scripts/preview_memory.py",
                  "scripts/preview_reservations.py"),
                 "Docker fixture qualification harness"),
                (("scripts/benchmark_sales_mapping.py", "scripts/cpu_workspace.py", "scripts/evaluate_sales_mapping.py",
                  "scripts/smoke_local_model.py"), "local CPU candidate evaluation harness"),
                (("scripts/summarize_local_sales.py",), "isolated spreadsheet launcher"),
                (("scripts/sales_import_broker.py",), "browser import broker"),
                (("scripts/import_worker_lease.py",), "browser import worker lease"),
            )
        ]
        print(json.dumps(results, indent=2))
        return

    if args.rust_branches is not None:
        report = json.loads(args.rust_branches.read_text(encoding="utf-8"))
        print(json.dumps(rust_coverage(report, gates["runtime"]["rust"]), indent=2))
        return

    report = json.loads((quality / "coverage.json").read_text(encoding="utf-8"))
    minimum = gates["spec_harness"]
    result = coverage_summary(report, ("tools/spec_harness.py",), minimum["scope"],
                              minimum["minimum_line_percent"], minimum["minimum_branch_percent"])
    print(json.dumps(result, indent=2))
    (quality / "coverage-summary.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
