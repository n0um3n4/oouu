#!/usr/bin/env python3
"""Enforce separate line and branch gates for the small spec harness only."""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def main() -> None:
    report = json.loads((ROOT / "quality" / "coverage.json").read_text())
    gates = json.loads((ROOT / "quality" / "gates.json").read_text())["spec_harness"]
    files = report["files"]
    selected = [value for key, value in files.items() if key.replace("\\", "/").endswith("tools/spec_harness.py")]
    if len(selected) != 1:
        raise AssertionError("coverage must include exactly the declared spec_harness.py")
    summary = selected[0]["summary"]
    lines = 100 * summary["covered_lines"] / summary["num_statements"]
    if not report["meta"].get("branch_coverage") or summary["num_branches"] == 0:
        raise AssertionError("branch measurement is required")
    branches = 100 * summary["covered_branches"] / summary["num_branches"]
    result = {"scope": gates["scope"], "statements": summary["num_statements"],
              "covered_statements": summary["covered_lines"],
              "branches": summary["num_branches"],
              "covered_branches": summary["covered_branches"],
              "line_percent": round(lines, 2), "branch_percent": round(branches, 2)}
    print(json.dumps(result, indent=2))
    if lines < gates["minimum_line_percent"] or branches < gates["minimum_branch_percent"]:
        raise AssertionError("spec harness coverage gate failed")
    (ROOT / "quality" / "coverage-summary.json").write_text(json.dumps(result, indent=2) + "\n")


if __name__ == "__main__":
    main()
