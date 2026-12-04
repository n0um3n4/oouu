"""Verify that absent or weak coverage cannot satisfy a preview gate."""

import unittest

from scripts.check_coverage import coverage_summary, rust_coverage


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
    def test_requires_measured_branches_in_each_rust_crate(self) -> None:
        def report(core: int, api: int, count: int = 100) -> dict:
            return {"type": "llvm.coverage.json.export", "data": [{"files": [
                {"filename": f"crates/{crate}/src/lib.rs", "summary": {
                    "lines": {"covered": 95, "count": 100},
                    "branches": {"covered": covered, "count": count},
                }}
                for crate, covered in (("core", core), ("api", api))
            ]}]}

        gate = {"line_percent": 95, "branch_percent": 90}
        self.assertEqual(rust_coverage(report(90, 91), gate)[0]["branches"]["covered"], 90)
        for invalid in (report(89, 100), report(100, 89), report(0, 0, 0), {}):
            with self.subTest(report=invalid), self.assertRaises(AssertionError):
                rust_coverage(invalid, gate)
        missing = report(99, 99)
        missing["data"][0]["files"].pop()
        with self.assertRaisesRegex(AssertionError, "missing the api crate"):
            rust_coverage(missing, gate)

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
