"""Test the grader independently of model behavior."""

from contextlib import nullcontext
from hashlib import sha256
import json
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from scripts import evaluate_sales_mapping as mapping


ENGLISH_CORPUS = mapping.CORPORA[mapping.MappingLanguage.ENGLISH]


class SalesMappingEvaluationTests(unittest.TestCase):
    def test_corpus_has_distinct_held_out_cases(self) -> None:
        cases = mapping.load_cases(ENGLISH_CORPUS.read_bytes())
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
        with (patch.dict(mapping.CORPORA, {mapping.MappingLanguage.ENGLISH: fake_corpus}),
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
        self.assertNotIn("held_out_repeatability", result)
        with patch.object(mapping, "evaluate", return_value=result), \
             patch("sys.argv", ["evaluate_sales_mapping.py", "engine", "model"]), \
             patch("builtins.print") as output:
            mapping.main()
        self.assertEqual(json.loads(output.call_args.args[0]), result)

    def test_repeats_only_held_out_queries_with_pinned_inputs_and_detects_a_changed_answer(self) -> None:
        cases = mapping.load_cases(ENGLISH_CORPUS.read_bytes())
        held_out = [case for case in cases if case.split is mapping.Split.HELD_OUT]
        observed_inputs = []

        def complete(prompt, *, grammar):
            observed = held_out[0].columns[0] if len(observed_inputs) == len(cases) else mapping.UNKNOWN
            observed_inputs.append((prompt, grammar))
            return prompt + json.dumps({"column": observed})

        fake = SimpleNamespace(manifest={"revision": "synthetic", "sha256": "synthetic"}, complete=complete)
        with patch.object(mapping, "local_cpu_backend", return_value=nullcontext(fake)) as launch:
            result = mapping.evaluate(Path("engine"), Path("model"), held_out_passes=3)

        launch.assert_called_once()
        initial = observed_inputs[:len(cases)]
        reserved = [inputs for case, inputs in zip(cases, initial, strict=True) if case.split is mapping.Split.HELD_OUT]
        self.assertEqual(observed_inputs[len(cases):], reserved * 2)
        encoded = json.dumps([(case.id, *inputs) for case, inputs in zip(cases, initial, strict=True)],
                             ensure_ascii=False, separators=(",", ":")).encode("utf-8")
        self.assertEqual(result["prompt_grammar_sha256"], sha256(encoded).hexdigest())
        repeated = result["held_out_repeatability"]
        self.assertEqual(repeated["passes"], 3)
        self.assertEqual(repeated["cases_per_pass"], 8)
        self.assertEqual(repeated["changed_case_ids"], [held_out[0].id])
        second, third = repeated["additional_passes"]
        self.assertEqual((second["pass_number"], third["pass_number"]), (2, 3))
        self.assertEqual(second["counts"]["wrong_mapping"], 1)
        self.assertEqual(third["counts"], result["counts"]["held_out"])
        self.assertEqual(len(result["trials"]), 20)

    def test_rejects_invalid_repeat_counts_before_loading_the_backend(self) -> None:
        with patch.object(mapping, "local_cpu_backend") as launch:
            for passes in (0, 4, True, 1.0):
                with self.subTest(passes=passes), self.assertRaisesRegex(ValueError, "held-out passes"):
                    mapping.evaluate(Path("engine"), Path("model"), held_out_passes=passes)
        launch.assert_not_called()

    def test_a_failed_repeat_cannot_publish_a_partial_report(self) -> None:
        backend = SimpleNamespace(manifest={"revision": "synthetic", "sha256": "synthetic"})
        calls = 0

        def complete(prompt, **_):
            nonlocal calls
            calls += 1
            if calls == 21:
                raise ValueError("synthetic backend stopped")
            return prompt + '{"column":"UNKNOWN"}'

        backend.complete = complete
        args = ["evaluate_sales_mapping.py", "engine", "model", "--held-out-passes", "2"]
        with (patch.object(mapping, "local_cpu_backend", return_value=nullcontext(backend)),
              patch("sys.argv", args), patch("sys.stderr"), patch("builtins.print") as output,
              self.assertRaises(SystemExit) as stopped):
            mapping.main()
        self.assertEqual(stopped.exception.code, 2)
        self.assertEqual(calls, 21)
        output.assert_not_called()

    def test_evaluation_cli_preserves_the_repeat_count_and_reports_preflight_failures(self) -> None:
        args = ["evaluate_sales_mapping.py", "engine", "model", "--held-out-passes", "2", "--language", "es"]
        with (patch("sys.argv", args), patch.object(mapping, "evaluate") as evaluate,
              patch("builtins.print"), patch("sys.stderr")):
            evaluate.return_value = {}
            mapping.main()
            evaluate.assert_called_once_with(Path("engine"), Path("model"), held_out_passes=2,
                                             language=mapping.MappingLanguage.SPANISH)
            evaluate.side_effect = ValueError("invalid corpus")
            with self.assertRaises(SystemExit) as stopped:
                mapping.main()
            self.assertEqual(stopped.exception.code, 2)

    def test_spanish_uses_its_own_reserved_cases_and_localized_prompts(self) -> None:
        language = mapping.MappingLanguage.SPANISH
        corpus = mapping.CORPORA[language].read_bytes()
        cases = mapping.load_cases(corpus)
        self.assertEqual(len(cases), 20)
        self.assertEqual(sum(case.split is mapping.Split.HELD_OUT for case in cases), 8)
        prompts = []

        def complete(prompt, *, grammar):
            prompts.append(prompt)
            self.assertIn(r'{\"column\":\"UNKNOWN\"}', grammar)
            return prompt + '{"column":"UNKNOWN"}'

        fake = SimpleNamespace(manifest={"revision": "synthetic", "sha256": "synthetic"}, complete=complete)
        with patch.object(mapping, "local_cpu_backend", return_value=nullcontext(fake)):
            result = mapping.evaluate(Path("engine"), Path("model"), language=language)
        self.assertEqual(result["language"], "es")
        self.assertEqual(result["corpus_sha256"], sha256(corpus).hexdigest())
        self.assertEqual(result["counts"]["held_out"]["correct_abstention"], 3)
        self.assertEqual(len(prompts), 20)
        self.assertTrue(all(prompt.startswith("Encabezados CSV:") for prompt in prompts))
        self.assertIn("¿Qué único encabezado representa el importe de la venta?", prompts[0])
