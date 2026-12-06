"""Check saved benchmark audits and the offline command using synthetic data."""

from contextlib import nullcontext
from copy import deepcopy
from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from scripts import evaluate_sales_mapping as mapping
from scripts.audit_sales_mapping import MAX_REPORT_BYTES, audit_benchmark, audit_matrix
from scripts.benchmark_sales_mapping import benchmark_conditions
from scripts.smoke_local_model import ROOT, CpuCandidate, CpuComparison, EvaluationProfile, read_evaluation_manifest


def example(
    profile: EvaluationProfile = CpuCandidate.REFERENCE,
    language: mapping.MappingLanguage = mapping.MappingLanguage.SPANISH,
    passes: int = 2,
) -> tuple[dict, str]:
    corpus = mapping.prepare_corpus(language)
    guess, invalid, *_ = [prepared.case for prepared in corpus.held_out if prepared.case.expected == mapping.UNKNOWN]
    overrides = {guess.id: guess.columns[0], invalid.id: None}
    answers = iter([
        overrides.get(prepared.case.id, prepared.case.expected) for prepared in corpus.inputs
    ] + [prepared.case.expected for _ in range(passes - 1) for prepared in corpus.held_out])
    backend = SimpleNamespace(
        manifest=read_evaluation_manifest(profile),
        complete=lambda prompt, **_: prompt + json.dumps({"column": next(answers)}),
    )
    with patch.object(mapping, "local_cpu_backend", return_value=nullcontext(backend)):
        evaluation = mapping.evaluate(
            Path("synthetic-archive"), Path("synthetic-model"), candidate=profile,
            language=corpus.language, held_out_passes=passes,
        )
    return {
        "schema_version": 1, "qualification": "candidate", "cpu_candidate": profile,
        "host": {"os": "Linux", "architecture": "x86_64"},
        "measurements": {"elapsed_ms": 12, "max_waited_child_rss_kib": 32},
        "conditions": benchmark_conditions(passes), "evaluation": evaluation,
    }, guess.id


def encode(report: dict) -> bytes:
    return json.dumps(report).encode()


class SalesMappingAuditTests(unittest.TestCase):
    def test_audits_current_reports_with_each_held_out_pass_visible(self) -> None:
        report, guess = example()
        data = encode(report)
        audit = audit_benchmark(data)
        self.assertEqual(audit["schema_version"], 1)
        self.assertEqual(audit["status"], "consistent")
        self.assertEqual(audit["report_sha256"], sha256(data).hexdigest())
        self.assertEqual(audit["qualification"], "candidate")
        self.assertEqual(audit["language"], "es")
        first, second = audit["held_out"]
        self.assertEqual((first["cases"], second["cases"]), (8, 8))
        self.assertEqual(first["guessed_on_abstention"], [guess])
        self.assertEqual(second["guessed_on_abstention"], [])
        self.assertEqual(first["counts"]["wrong_mapping"], 1)
        self.assertEqual(first["counts"]["invalid_output"], 1)
        self.assertNotIn("wrong_mapping", second["counts"])

    def test_audits_historical_grades_but_reports_missing_pins(self) -> None:
        for name, guess in (("candidate", "missing-date"), ("reference", "ambiguous-currency")):
            path = ROOT / "quality" / f"linux-model-{name}-benchmark.json"
            audit = audit_benchmark(path.read_bytes())
            self.assertEqual(audit["status"], "incomplete")
            self.assertIn("prompt_grammar_sha256", audit["missing_evidence"])
            self.assertIn("header_review", audit["missing_evidence"])
            self.assertEqual(audit["held_out"][0]["guessed_on_abstention"], [guess])

        report, _ = example()
        del report["evaluation"]["header_review"]["policy_sha256"]
        self.assertEqual(audit_benchmark(encode(report))["missing_evidence"], ["header_review.policy_sha256"])

    def test_comparison_can_be_audited_individually(self) -> None:
        report, _ = example(CpuComparison.QWEN3)
        audit = audit_benchmark(encode(report))
        self.assertIs(audit["cpu_candidate"], CpuComparison.QWEN3)
        self.assertEqual(audit["status"], "consistent")
        self.assertFalse((ROOT / "models" / "catalog" / f"{CpuComparison.QWEN3.value}.json").exists())

        with TemporaryDirectory() as directory:
            path = Path(directory) / "comparison.json"
            path.write_bytes(encode(report))
            with self.assertRaisesRegex(ValueError, "matrix requires a download candidate"):
                audit_matrix([path])

    def test_rejects_changed_identity_trials_and_derived_evidence(self) -> None:
        report, _ = example()
        for path, value, message in (
            (("schema_version",), True, "benchmark version"),
            (("qualification",), "qualified", "qualification"),
            (("cpu_candidate",), "qwen2.5-0.5b-q4-k-m", "cpu_candidate"),
            (("host", "architecture"), "aarch64", "host"),
            (("measurements", "elapsed_ms"), -1, "elapsed_ms"),
            (("measurements", "max_waited_child_rss_kib"), True, "max_waited_child_rss_kib"),
            (("evaluation", "model_sha256"), "wrong", "pinned candidate"),
            (("evaluation", "backend_archive_sha256"), "wrong", "backend archive"),
            (("evaluation", "language"), "fr", "unknown benchmark language"),
            (("evaluation", "corpus_sha256"), "wrong", "corpus digest"),
            (("evaluation", "prompt_grammar_sha256"), "wrong", "prompt_grammar_sha256"),
            (("evaluation", "trials"), [], "trial count"),
            (("evaluation", "trials"), {}, "trial count"),
            (("evaluation", "trials", 0, "observed"), "wrong", "unsupported answer"),
            (("evaluation", "trials", 0, "observed"), 5, "unsupported answer"),
            (("evaluation", "trials", 0, "outcome"), "wrong_mapping", "trial"),
            (("evaluation", "counts"), {}, "outcome counts"),
            (("evaluation", "held_out_repeatability", "additional_passes"), {}, "number of additional"),
            (("evaluation", "held_out_repeatability", "additional_passes"), [], "number of additional"),
            (("evaluation", "held_out_repeatability", "changed_case_ids"), [], "repeatability"),
            (("evaluation", "header_review", "policy_sha256"), "wrong", "header review"),
            (("conditions", "held_out_passes"), 1, "conditions.held_out_passes"),
        ):
            with self.subTest(path=path, value=value), self.assertRaisesRegex(ValueError, message):
                changed = deepcopy(report)
                parent = changed
                for key in path[:-1]:
                    parent = parent[key]
                parent[path[-1]] = value
                audit_benchmark(encode(changed))

    def test_refuses_invalid_json_envelopes(self) -> None:
        for data, message in (
            (b" " * (MAX_REPORT_BYTES + 1), "exceeds 128 KiB"),
            (b'{"evaluation":{},"evaluation":{}}', "duplicate JSON"),
            (b'{"score":NaN}', "nonfinite"),
            (b"[]", "benchmark"),
        ):
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                audit_benchmark(data)

    def test_command_distinguishes_consistency_missing_evidence_and_invalid_reports(self) -> None:
        report, _ = example()
        historical = (ROOT / "quality" / "linux-model-reference-benchmark.json").read_bytes()
        command = [sys.executable, "-m", "scripts.audit_sales_mapping"]
        for data, code, status in (
            (encode(report), 0, "consistent"), (historical, 1, "incomplete"), (b"{}", 2, None),
        ):
            with self.subTest(code=code):
                result = subprocess.run(command, cwd=ROOT, input=data, capture_output=True, check=False)
                self.assertEqual(result.returncode, code, result.stderr.decode())
                if status is None:
                    self.assertEqual(result.stdout, b"")
                    self.assertIn(b"benchmark version", result.stderr)
                else:
                    self.assertEqual(json.loads(result.stdout)["status"], status)


class SalesMappingMatrixTests(unittest.TestCase):
    def setUp(self) -> None:
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.paths = []
        for profile in CpuCandidate:
            path = Path(directory.name, f"{profile} en.json")
            report, _ = example(profile, mapping.MappingLanguage.ENGLISH, mapping.MAX_HELD_OUT_PASSES)
            path.write_bytes(encode(report))
            self.paths.append(path)

    def run_matrix(self, paths: list[Path]) -> subprocess.CompletedProcess[bytes]:
        return subprocess.run(
            [sys.executable, "-m", "scripts.audit_sales_mapping", "--matrix", *paths],
            cwd=ROOT, capture_output=True, check=False, timeout=10,
        )

    def test_cli_audits_english_candidates_in_canonical_order_and_preserves_guesses(self) -> None:
        result = self.run_matrix(self.paths[::-1])
        self.assertEqual(result.returncode, 0, result.stderr.decode())
        matrix = json.loads(result.stdout)
        self.assertEqual(matrix["status"], "consistent")
        self.assertEqual(matrix["missing_benchmarks"], [])
        self.assertEqual(matrix["short_benchmarks"], [])
        self.assertEqual(matrix["required_held_out_passes"], 3)
        benchmarks = matrix["benchmarks"]
        self.assertEqual(
            [(item["cpu_candidate"], item["language"]) for item in benchmarks],
            [(candidate, mapping.MappingLanguage.ENGLISH) for candidate in CpuCandidate],
        )
        for benchmark, path in zip(benchmarks, self.paths, strict=True):
            self.assertEqual(benchmark["report_sha256"], sha256(path.read_bytes()).hexdigest())
            self.assertEqual(benchmark["qualification"], "candidate")
            self.assertEqual([len(run["guessed_on_abstention"]) for run in benchmark["held_out"]], [1, 0, 0])

    def test_incomplete_matrix_identifies_missing_candidates_short_runs_and_missing_pins(self) -> None:
        missing = self.run_matrix(self.paths[:-1])
        self.assertEqual(missing.returncode, 1, missing.stderr.decode())
        matrix = json.loads(missing.stdout)
        identity = {"cpu_candidate": CpuCandidate.REFERENCE, "language": mapping.MappingLanguage.ENGLISH}
        self.assertEqual(matrix["status"], "incomplete")
        self.assertEqual(matrix["missing_benchmarks"], [identity])

        report, _ = example(language=mapping.MappingLanguage.ENGLISH)
        self.paths[-1].write_bytes(encode(report))
        short = audit_matrix(self.paths)
        self.assertEqual(short["status"], "incomplete")
        self.assertEqual(short["missing_benchmarks"], [])
        self.assertEqual(short["short_benchmarks"], [identity])

        report, _ = example(language=mapping.MappingLanguage.ENGLISH, passes=3)
        del report["evaluation"]["prompt_grammar_sha256"]
        self.paths[-1].write_bytes(encode(report))
        incomplete = audit_matrix(self.paths)
        self.assertEqual(incomplete["status"], "incomplete")
        self.assertEqual(incomplete["short_benchmarks"], [])
        self.assertEqual(incomplete["benchmarks"][-1]["missing_evidence"], ["prompt_grammar_sha256"])

    def test_refuses_duplicate_overlong_and_invalid_matrix_inputs(self) -> None:
        for paths, error in (
            ([self.paths[0]] * 2, "duplicate benchmark"),
            (self.paths + [self.paths[0]], "expected at most 2 benchmark files"),
            ([self.paths[0].with_suffix(".missing")], "No such file"),
        ):
            with self.subTest(error=error):
                result = self.run_matrix(paths)
                self.assertEqual(result.returncode, 2)
                self.assertEqual(result.stdout, b"")
                self.assertIn(error, result.stderr.decode())

        self.paths[0].write_bytes(b" " * (MAX_REPORT_BYTES + 1))
        result = self.run_matrix(self.paths)
        self.assertEqual(result.returncode, 2)
        self.assertEqual(result.stdout, b"")
        self.assertIn(f"{self.paths[0]}: benchmark report exceeds 128 KiB", result.stderr.decode())

    def test_english_matrix_rejects_a_report_for_another_language(self) -> None:
        spanish, _ = example(language=mapping.MappingLanguage.SPANISH, passes=3)
        self.paths[-1].write_bytes(encode(spanish))
        result = self.run_matrix(self.paths)
        self.assertEqual(result.returncode, 2)
        self.assertEqual(result.stdout, b"")
        self.assertIn(b"the release matrix requires an English benchmark", result.stderr)

    @unittest.skipUnless(hasattr(os, "mkfifo"), "requires named pipes")
    def test_matrix_refuses_a_named_pipe_without_waiting_for_a_writer(self) -> None:
        fifo = self.paths[0].with_suffix(".fifo")
        os.mkfifo(fifo)
        result = self.run_matrix([fifo])
        self.assertEqual(result.returncode, 2)
        self.assertIn("must be a regular benchmark file", result.stderr.decode())
