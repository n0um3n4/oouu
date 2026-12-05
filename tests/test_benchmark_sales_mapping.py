"""Test the CPU candidate measurement contract without model assets."""

import json
from pathlib import Path
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from scripts import benchmark_sales_mapping as candidate
from scripts.smoke_local_model import CpuComparison


class SalesMappingBenchmarkTests(unittest.TestCase):
    def setUp(self) -> None:
        linux = SimpleNamespace(system="Linux", machine="x86_64", release="test-kernel")
        self.enterContext(patch.object(candidate.platform, "uname", return_value=linux))
        self.interfaces = self.enterContext(
            patch.object(candidate.socket, "if_nameindex", return_value=[(1, "lo")])
        )
        self.usage = Mock(side_effect=[SimpleNamespace(ru_maxrss=0), SimpleNamespace(ru_maxrss=1024)])
        self.enterContext(patch.dict(sys.modules, {
            "resource": SimpleNamespace(RUSAGE_CHILDREN=-1, getrusage=self.usage),
        }))
        self.enterContext(patch.object(candidate.os, "sched_getaffinity", return_value={0, 1}, create=True))
        self.evaluation = {"counts": {"held_out": {"wrong_mapping": 1}}}
        self.evaluate = self.enterContext(patch.object(candidate, "evaluate", return_value=self.evaluation))
        self.archive = Path("backend.tar.gz")
        self.model = Path("candidate.gguf")

    def test_records_elapsed_time_peak_child_memory_and_quality(self) -> None:
        with patch.object(candidate, "perf_counter_ns", side_effect=[1_000, 19_001_000]):
            report = candidate.benchmark(self.archive, self.model)
        self.evaluate.assert_called_once_with(self.archive, self.model, candidate=candidate.CpuCandidate.SMALL,
                                              held_out_passes=1, language=candidate.MappingLanguage.ENGLISH)
        self.assertEqual(report["measurements"], {"elapsed_ms": 19, "max_waited_child_rss_kib": 1024})
        self.assertEqual(report["conditions"]["network_interfaces"], ["lo"])
        self.assertEqual(report["conditions"]["completion_network_namespace"], "private")
        self.assertEqual(report["conditions"]["stdout_limit_bytes"], 64 * 1024)
        self.assertEqual(report["conditions"]["stderr_limit_bytes"], 256 * 1024)
        self.assertEqual(report["conditions"]["held_out_passes"], 1)
        self.assertEqual(report["host"]["logical_cpus_available"], 2)
        self.assertEqual(report["evaluation"], self.evaluation)
        self.assertEqual(report["qualification"], "candidate")
        self.assertEqual(report["cpu_candidate"], "qwen2.5-0.5b-q4-k-m")

    def test_refuses_a_networked_or_previously_used_process(self) -> None:
        self.interfaces.return_value = [(1, "lo"), (2, "eth0")]
        with self.assertRaisesRegex(ValueError, "only loopback"):
            candidate.benchmark(self.archive, self.model)
        self.interfaces.return_value = [(1, "lo")]
        self.usage.side_effect = None
        self.usage.return_value = SimpleNamespace(ru_maxrss=1)
        with self.assertRaisesRegex(ValueError, "fresh process"):
            candidate.benchmark(self.archive, self.model)
        self.evaluate.assert_not_called()

    def test_missing_process_measurement_fails(self) -> None:
        self.usage.side_effect = None
        self.usage.return_value = SimpleNamespace(ru_maxrss=0)
        with self.assertRaisesRegex(ValueError, "completed child process"):
            candidate.benchmark(self.archive, self.model)

    def test_cli_emits_json_and_returns_nonzero_for_a_failed_preflight(self) -> None:
        args = ["benchmark_sales_mapping.py", str(self.archive), str(self.model)]
        with patch.object(sys, "argv", args), patch("builtins.print") as output, \
             patch.dict(candidate.os.environ, {"OOUU_MODEL_CANDIDATE": "qwen2.5-1.5b-q4-k-m",
                                               "OOUU_MODEL_HELD_OUT_PASSES": "3",
                                               "OOUU_MODEL_EVAL_LANGUAGE": "es"}):
            candidate.main()
        report = json.loads(output.call_args.args[0])
        self.assertEqual(report["evaluation"], self.evaluation)
        self.assertEqual(report["cpu_candidate"], "qwen2.5-1.5b-q4-k-m")
        self.assertEqual(report["conditions"]["held_out_passes"], 3)
        self.evaluate.assert_called_once_with(self.archive, self.model, candidate=candidate.CpuCandidate.REFERENCE,
                                              held_out_passes=3, language=candidate.MappingLanguage.SPANISH)
        with patch.object(sys, "argv", args), patch.object(candidate.platform, "uname") as uname, \
                patch("sys.stderr"):
            uname.return_value = SimpleNamespace(system="Darwin", machine="arm64")
            with self.assertRaises(SystemExit) as raised:
                candidate.main()
        self.assertEqual(raised.exception.code, 2)

    def test_cli_accepts_only_pinned_candidate_names(self) -> None:
        args = ["benchmark_sales_mapping.py", str(self.archive), str(self.model),
                "--candidate", "./custom.json"]
        with patch.object(sys, "argv", args), patch("sys.stderr"), self.assertRaises(SystemExit) as raised:
            candidate.main()
        self.assertEqual(raised.exception.code, 2)
        self.evaluate.assert_not_called()

    def test_cli_selects_the_pinned_comparison_from_the_environment(self) -> None:
        args = ["benchmark_sales_mapping.py", str(self.archive), str(self.model)]
        profile = CpuComparison.QWEN3
        with patch.object(sys, "argv", args), patch("builtins.print") as output, \
             patch.dict(candidate.os.environ, {"OOUU_MODEL_CANDIDATE": profile.value,
                                               "OOUU_MODEL_HELD_OUT_PASSES": "3",
                                               "OOUU_MODEL_EVAL_LANGUAGE": "es"}):
            candidate.main()
        self.assertEqual(json.loads(output.call_args.args[0])["cpu_candidate"], profile.value)
        self.evaluate.assert_called_once_with(self.archive, self.model, candidate=profile,
                                              held_out_passes=3, language=candidate.MappingLanguage.SPANISH)

    def test_cli_rejects_an_unknown_profile_from_the_environment(self) -> None:
        args = ["benchmark_sales_mapping.py", str(self.archive), str(self.model)]
        with patch.object(sys, "argv", args), patch("sys.stderr"), \
             patch.dict(candidate.os.environ, {"OOUU_MODEL_CANDIDATE": "./custom.json"}), \
             self.assertRaises(SystemExit) as raised:
            candidate.main()
        self.assertEqual(raised.exception.code, 2)
        self.evaluate.assert_not_called()

    def test_cli_rejects_unknown_languages_before_evaluation(self) -> None:
        args = ["benchmark_sales_mapping.py", str(self.archive), str(self.model), "--language", "fr"]
        with patch.object(sys, "argv", args), patch("sys.stderr"), self.assertRaises(SystemExit) as raised:
            candidate.main()
        self.assertEqual(raised.exception.code, 2)
        self.evaluate.assert_not_called()
