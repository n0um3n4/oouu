"""Check saved benchmark audits and the offline command using synthetic data."""

from contextlib import nullcontext
from copy import deepcopy
from hashlib import sha256
import json
from pathlib import Path
import subprocess
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from scripts import evaluate_sales_mapping as mapping
from scripts.audit_sales_mapping import MAX_REPORT_BYTES, audit_benchmark
from scripts.benchmark_sales_mapping import benchmark_conditions
from scripts.smoke_local_model import ROOT, CpuCandidate, read_candidate_manifest


def example() -> tuple[dict, str]:
    corpus = mapping.prepare_corpus(mapping.MappingLanguage.SPANISH)
    guess, invalid, *_ = [prepared.case for prepared in corpus.held_out if prepared.case.expected == mapping.UNKNOWN]
    overrides = {guess.id: guess.columns[0], invalid.id: None}
    answers = iter([
        overrides.get(prepared.case.id, prepared.case.expected) for prepared in corpus.inputs
    ] + [prepared.case.expected for prepared in corpus.held_out])
    profile = CpuCandidate.REFERENCE
    backend = SimpleNamespace(
        manifest=read_candidate_manifest(profile),
        complete=lambda prompt, **_: prompt + json.dumps({"column": next(answers)}),
    )
    with patch.object(mapping, "local_cpu_backend", return_value=nullcontext(backend)):
        evaluation = mapping.evaluate(
            Path("synthetic-archive"), Path("synthetic-model"), candidate=profile,
            language=corpus.language, held_out_passes=2,
        )
    return {
        "schema_version": 1, "qualification": "candidate", "cpu_candidate": profile,
        "host": {"os": "Linux", "architecture": "x86_64"},
        "measurements": {"elapsed_ms": 12, "max_waited_child_rss_kib": 32},
        "conditions": benchmark_conditions(2), "evaluation": evaluation,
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
