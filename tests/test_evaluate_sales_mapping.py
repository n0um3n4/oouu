"""Test the grader independently of model behavior."""

from contextlib import nullcontext
import json
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from scripts import evaluate_sales_mapping as mapping


class SalesMappingEvaluationTests(unittest.TestCase):
    def test_corpus_has_distinct_held_out_cases(self) -> None:
        cases = mapping.load_cases(mapping.CORPUS.read_bytes())
        self.assertEqual(len(cases), 20)
        self.assertEqual(sum(case["split"] == "held_out" for case in cases), 8)
        self.assertIn(r'{\"column\":\"UNKNOWN\"}', mapping.grammar_for(cases[0]["columns"]))

    def test_corpus_rejects_invalid_cases(self) -> None:
        original = {"id": "example", "split": "development", "columns": ["amount"],
                    "expected": "amount", "field": "sale amount"}
        for change in ({"id": "/bad"}, {"expected": "tax"}, {"split": "other"},
                       {"columns": ["amount", "amount"]}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                mapping.load_cases(json.dumps({"schema_version": 1, "cases": [original | change]}).encode())
        with self.assertRaises(ValueError):
            mapping.load_cases(b'{"schema_version":2,"cases":[]}')

    def test_grader_distinguishes_invalid_wrong_and_abstaining_results(self) -> None:
        case = {"columns": ["amount", "quantity"], "expected": "amount"}
        for raw, expected in (
            ('prefix {"column":"amount"}', "correct_mapping"),
            ('prefix {"column":"amount"} [end of text]\n', "correct_mapping"),
            ('prefix {"column":"amount"} additional text', "invalid_output"),
            ('prefix {"column":"quantity"}', "wrong_mapping"),
            ('prefix {"column":"UNKNOWN"}', "unnecessary_abstention"),
            ('prefix {"column":"other"}', "invalid_output"),
            ('prefix {"wrong":"amount"}', "invalid_output"),
            ('prefix {"column":', "invalid_output"),
            ('{"column":"amount"}', "invalid_output"),
        ):
            with self.subTest(raw=raw):
                self.assertEqual(mapping.grade(raw, "prefix", case)[0], expected)
        self.assertEqual(mapping.grade('prefix {"column":"UNKNOWN"}', "prefix",
                                       case | {"expected": "UNKNOWN"})[0], "correct_abstention")

    def test_reports_separate_counts_for_the_reserved_split(self) -> None:
        fake = SimpleNamespace(
            manifest={"revision": "synthetic", "sha256": "synthetic"},
            complete=lambda prompt, **_: prompt + '{"column":"UNKNOWN"}',
        )
        with patch.object(mapping, "local_cpu_backend", return_value=nullcontext(fake)):
            result = mapping.evaluate(Path("engine"), Path("model"))
        self.assertEqual(sum(result["counts"]["held_out"].values()), 8)
        self.assertEqual(result["counts"]["held_out"]["correct_abstention"], 3)
        with patch.object(mapping, "evaluate", return_value=result), \
             patch("sys.argv", ["evaluate_sales_mapping.py", "engine", "model"]), \
             patch("builtins.print") as output:
            mapping.main()
        self.assertEqual(json.loads(output.call_args.args[0]), result)
