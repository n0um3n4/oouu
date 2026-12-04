"""Test the CPU candidate measurement contract without model assets."""

import json
from pathlib import Path
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from scripts import benchmark_sales_mapping as candidate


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
        self.evaluate.assert_called_once_with(self.archive, self.model)
        self.assertEqual(report["measurements"], {"elapsed_ms": 19, "max_waited_child_rss_kib": 1024})
        self.assertEqual(report["conditions"]["network_interfaces"], ["lo"])
        self.assertEqual(report["host"]["logical_cpus_available"], 2)
        self.assertEqual(report["evaluation"], self.evaluation)
        self.assertEqual(report["qualification"], "candidate")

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
        with patch.object(sys, "argv", args), patch("builtins.print") as output:
            candidate.main()
        self.assertEqual(json.loads(output.call_args.args[0])["evaluation"], self.evaluation)
        with patch.object(sys, "argv", args), patch.object(candidate.platform, "uname") as uname, \
                patch("sys.stderr"):
            uname.return_value = SimpleNamespace(system="Darwin", machine="arm64")
            with self.assertRaises(SystemExit) as raised:
                candidate.main()
        self.assertEqual(raised.exception.code, 2)
