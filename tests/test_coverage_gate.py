"""Verify that absent or weak coverage cannot satisfy a preview gate."""

import unittest

from scripts.check_coverage import coverage_summary


SOURCE = "tools/sales_csv.py"


def measured(lines: int = 95, branches: int = 90) -> dict:
    return {
        "meta": {"branch_coverage": True},
        "files": {SOURCE: {"summary": {
            "num_statements": 100, "covered_lines": lines,
            "num_branches": 100, "covered_branches": branches,
        }}},
    }


class CoverageGateTests(unittest.TestCase):
    def test_requires_independent_line_and_branch_thresholds(self) -> None:
        result = coverage_summary(measured(), (SOURCE,), "worker", 95, 90)
        self.assertEqual((result["line_percent"], result["branch_percent"]), (95, 90))
        for weak_report in (measured(lines=94, branches=100), measured(lines=100, branches=89)):
            with self.subTest(report=weak_report), self.assertRaisesRegex(AssertionError, "gate failed"):
                coverage_summary(weak_report, (SOURCE,), "worker", 95, 90)

    def test_requires_each_expected_file_and_branch_measurement(self) -> None:
        report = measured()
        with self.assertRaisesRegex(AssertionError, "exactly one"):
            coverage_summary(report, (SOURCE, "tools/sales_preview.py"), "worker", 95, 90)
        report["files"]["/tmp/copied/" + SOURCE] = report["files"][SOURCE]
        with self.assertRaisesRegex(AssertionError, "exactly one"):
            coverage_summary(report, (SOURCE,), "worker", 95, 90)
        report = measured()
        report["meta"]["branch_coverage"] = False
        with self.assertRaisesRegex(AssertionError, "branch measurement"):
            coverage_summary(report, (SOURCE,), "worker", 95, 90)
