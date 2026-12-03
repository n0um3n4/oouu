#!/usr/bin/env python3
"""Run the specification suite, reject empty discovery, and record its scope."""

import json
from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))


def main() -> None:
    suite = unittest.defaultTestLoader.discover(str(ROOT / "tests"))
    result = unittest.TextTestRunner(verbosity=1).run(suite)
    passed = result.testsRun > 0 and result.wasSuccessful() and not result.skipped
    summary = {"scope": "executable specification harness only",
               "tests_run": result.testsRun, "failures": len(result.failures),
               "errors": len(result.errors), "skipped": len(result.skipped),
               "status": "passed" if passed else "failed"}
    (ROOT / "quality" / "test-results.json").write_text(json.dumps(summary, indent=2) + "\n")
    if result.testsRun == 0:
        print("No specification tests ran.", file=sys.stderr)
    if result.skipped:
        print("The specification suite must run without skips.", file=sys.stderr)
    if not passed:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
