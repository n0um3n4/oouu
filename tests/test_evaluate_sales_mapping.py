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
        self.assertEqual(sum(case.split is mapping.Split.HELD_OUT for case in cases), 8)
        self.assertIn(r'{\"column\":\"UNKNOWN\"}', mapping.grammar_for(cases[0].columns))

    def test_corpus_rejects_invalid_cases(self) -> None:
        original = {"id": "example", "split": "development", "columns": ["amount"],
                    "expected": "amount", "field": "sale amount"}
        for change, diagnostic in (
            ({"id": "/bad"}, "identifier"), ({"columns": [42]}, "identifier"),
            ({"expected": "tax"}, "expected outcome"), ({"split": "other"}, "unknown corpus split"),
            ({"columns": ["amount", "amount"]}, "duplicate case or column"),
            ({"columns": "amount"}, "column list"), ({"columns": []}, "column list"),
            ({"field": True}, "field description"), ({"field": "  "}, "field description"),
            ({"unrecognized": "field"}, "case fields"),
        ):
            with self.subTest(change=change), self.assertRaisesRegex(ValueError, diagnostic):
                mapping.load_cases(json.dumps({"schema_version": 1, "cases": [original | change]}).encode())

    def test_rejects_invalid_corpus_envelopes_and_empty_splits(self) -> None:
        for data, diagnostic in (
            (b'[]', "corpus object"),
            (b'{"schema_version":2,"cases":[]}', "corpus version"),
            (b'{"schema_version":true,"cases":[]}', "corpus version"),
            (b'{"schema_version":1,"cases":{}}', "list of sales mapping cases"),
            (b'{"schema_version":1,"cases":[null]}', "case fields"),
            (b'{"schema_version":1,"cases":[]}', "development and held-out"),
            (b'{"schema_version":1,"cases":[],"cases":[]}', "duplicate JSON object keys"),
        ):
            with self.subTest(data=data), self.assertRaisesRegex(ValueError, diagnostic):
                mapping.load_cases(data)

    def test_rejects_duplicate_queries_even_if_reordered_or_relabeled(self) -> None:
        original = {"id": "example", "split": "development", "columns": ["amount", "tax"],
                    "field": "sale amount", "expected": "amount"}
        held_out = original | {"split": "held_out", "columns": ["tax", "amount"], "field": "Sale amount"}
        for second, diagnostic in (
            (held_out, "duplicate case or column"),
            (held_out | {"id": "different"}, "duplicate mapping query"),
        ):
            data = json.dumps({"schema_version": 1, "cases": [original, second]}).encode()
            with self.subTest(second=second), self.assertRaisesRegex(ValueError, diagnostic):
                mapping.load_cases(data)

    def test_invalid_corpus_stops_before_loading_the_backend(self) -> None:
        data = json.dumps({"schema_version": 1, "cases": [
            {"id": "amount", "split": "development", "columns": ["amount"], "field": "amount", "expected": "amount"},
        ]}).encode()
        fake_corpus = SimpleNamespace(read_bytes=lambda: data)
        with (patch.object(mapping, "CORPUS", fake_corpus),
              patch.object(mapping, "local_cpu_backend") as launch,
              self.assertRaisesRegex(ValueError, "development and held-out")):
            mapping.evaluate(Path("engine"), Path("model"))
        launch.assert_not_called()

    def test_grader_distinguishes_invalid_wrong_and_abstaining_results(self) -> None:
        columns = ("amount", "quantity")
        for raw, expected in (
            ('prefix {"column":"amount"}', "correct_mapping"),
            ('prefix {"column":"amount"} [end of text]\n', "correct_mapping"),
            ('prefix {"column":"amount"} additional text', "invalid_output"),
            ('prefix {"column":"quantity"}', "wrong_mapping"),
            ('prefix {"column":"UNKNOWN"}', "unnecessary_abstention"),
            ('prefix {"column":"other"}', "invalid_output"),
            ('prefix {"wrong":"amount"}', "invalid_output"),
            ('prefix {"column":"UNKNOWN","col\\u0075mn":"amount"}', "invalid_output"),
            ('prefix {"column":["amount"]}', "invalid_output"),
            ('prefix ' + '[' * 2000 + ']' * 2000, "invalid_output"),
            ('prefix {"column":', "invalid_output"),
            ('{"column":"amount"}', "invalid_output"),
        ):
            with self.subTest(raw=raw):
                self.assertEqual(mapping.grade(raw, "prefix", columns, "amount")[0], expected)
        self.assertEqual(mapping.grade('prefix {"column":"UNKNOWN"}', "prefix",
                                       columns, "UNKNOWN")[0], "correct_abstention")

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
