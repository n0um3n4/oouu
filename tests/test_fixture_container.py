"""Test the qualification harness with a synthetic Docker command boundary."""

from hashlib import sha256
import json
from pathlib import Path
from subprocess import CompletedProcess, TimeoutExpired
import unittest
from unittest.mock import patch

from scripts import check_fixture_container as check


class FixtureContainerTests(unittest.TestCase):
    def test_build_context_contains_only_worker_sources(self) -> None:
        def fake_build(command, **kwargs):
            root = Path(command[-1])
            files = {path.relative_to(root).as_posix() for path in root.rglob("*") if path.is_file()}
            self.assertEqual(files, set(check.WORKER_FILES))
            Path(command[command.index("--iidfile") + 1]).write_text("sha256:fixture\n")
            self.assertEqual(command[command.index("--network") + 1], "none")

        with patch.object(check.subprocess, "run", side_effect=fake_build):
            self.assertEqual(check.build_image(check.ROOT), "sha256:fixture")

    def test_docker_invocation_disables_network_and_cleans_up_on_timeout(self) -> None:
        with patch.object(check.subprocess, "run") as run:
            check.run_worker("sha256:fixture", b"fixture")
            command = run.call_args.args[0]
            self.assertIn("--read-only", command)
            self.assertEqual(command[command.index("--network") + 1], "none")
            self.assertNotIn("--mount", command)

            run.side_effect = [TimeoutExpired("docker", 30), CompletedProcess([], 0)]
            with self.assertRaises(TimeoutExpired):
                check.run_worker("sha256:fixture", b"", probe=True)
            started = run.call_args_list[-2].args[0]
            self.assertIn("--entrypoint", started)
            self.assertEqual(run.call_args.args[0][-1], started[started.index("--name") + 1])

    def test_qualification_requires_every_check(self) -> None:
        expected = check.RESPONSE + (check.ROOT / "quality/demo-result.json").read_bytes()
        success = CompletedProcess([], 0, expected, b"")
        summary = CompletedProcess([], 0, check.SUMMARY_RESPONSE + json.dumps({
            "source_sha256": sha256(check.SUMMARY_INPUT).hexdigest(), "source_lines": [2, 3],
            "csv_contract": "synthetic-sales-csv-v1", "rows": 2, "currency": "MXN", "total": "0.09",
        }).encode(), b"")
        rejected = CompletedProcess([], 1, b"", b"invalid sales worker request header")
        isolated = CompletedProcess([], 0, b"fixture worker isolation verified\n", b"")
        mismatch = CompletedProcess([], 0, b"unexpected", b"")
        with patch.object(check, "build_image", return_value="sha256:fixture"), \
             patch.object(check, "run_worker") as run:
            run.side_effect = [success, summary, rejected, isolated]
            self.assertEqual(check.qualify()["status"], "passed")
            for results, reason in (
                ([mismatch], "diverged"),
                ([success, mismatch], "invalid summary frame"),
                ([success, CompletedProcess([], 0, check.SUMMARY_RESPONSE + b'{}', b"")], "wrong summary"),
                ([success, summary, mismatch], "did not reject"),
                ([success, summary, rejected, mismatch], "did not complete"),
            ):
                with self.subTest(reason=reason), self.assertRaisesRegex(AssertionError, reason):
                    run.side_effect = results
                    check.qualify()
