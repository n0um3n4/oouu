"""Check the specification runner's exit status and evidence file together."""

import json
from pathlib import Path
import runpy
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest


RUNNER = Path(__file__).resolve().parents[1] / "scripts" / "run_tests.py"


class SpecificationRunnerTests(unittest.TestCase):
    def test_loading_runner_does_not_start_discovery(self) -> None:
        module = runpy.run_path(str(RUNNER))
        self.assertTrue(callable(module["main"]))

    def test_reports_current_outcome_for_each_suite(self) -> None:
        cases = (
            ("passing", "    def test_example(self): pass\n", 0, 1, 0, 0),
            ("failing", "    def test_example(self): self.fail()\n", 1, 1, 0, 1),
            ("skipped", "    @unittest.skip('unavailable')\n"
             "    def test_example(self): pass\n"
             "    def test_other(self): pass\n", 1, 2, 1, 0),
            ("empty", "", 1, 0, 0, 0),
        )
        for name, methods, code, run, skipped, failures in cases:
            with self.subTest(suite=name), TemporaryDirectory() as directory:
                root = Path(directory)
                for folder in ("scripts", "tests", "quality"):
                    (root / folder).mkdir()
                shutil.copyfile(RUNNER, root / "scripts" / RUNNER.name)
                if methods:
                    (root / "tests" / "test_example.py").write_text(
                        "import unittest\n\nclass Example(unittest.TestCase):\n" + methods,
                        encoding="utf-8",
                    )
                report = root / "quality" / "test-results.json"
                report.write_text('{"status":"stale"}', encoding="utf-8")
                result = subprocess.run(
                    [sys.executable, str(root / "scripts" / RUNNER.name)],
                    capture_output=True, text=True, check=False,
                )
                self.assertEqual(result.returncode, code, result.stderr)
                summary = json.loads(report.read_text(encoding="utf-8"))
                self.assertEqual(summary["status"], "passed" if code == 0 else "failed")
                self.assertEqual(summary["tests_run"], run)
                self.assertEqual(summary["skipped"], skipped)
                self.assertEqual(summary["failures"], failures)
