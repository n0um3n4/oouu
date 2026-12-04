"""Test the qualification harness with a synthetic Docker command boundary."""

from contextlib import nullcontext, redirect_stdout
import csv
from hashlib import sha256
from io import StringIO
import json
from pathlib import Path
import runpy
from subprocess import CompletedProcess, TimeoutExpired, run
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from scripts import build_preview_core as core
from scripts import check_fixture_container as check
from scripts.sales_xlsx_fixture import fixture_workbook


class FixtureContainerTests(unittest.TestCase):
    def test_build_context_contains_only_worker_sources(self) -> None:
        def fake_build(command, **kwargs):
            root = Path(command[-1])
            files = {path.relative_to(root).as_posix() for path in root.rglob("*") if path.is_file()}
            self.assertEqual(files, {check.WORKER_DOCKERFILE, *check.WORKER_FILES})
            Path(command[command.index("--iidfile") + 1]).write_text("sha256:fixture\n")
            self.assertEqual(command[command.index("--network") + 1], "none")

        with patch.object(check.subprocess, "run", side_effect=fake_build):
            self.assertEqual(check.build_image(check.ROOT), "sha256:fixture")

    def test_core_build_context_excludes_worker_tools_tests_and_runtime_data(self) -> None:
        def fake_build(command, **kwargs):
            context = Path(command[-1])
            files = {path.relative_to(context).as_posix()
                     for path in context.rglob("*") if path.is_file()}
            self.assertIn(core.DOCKERFILE, files)
            self.assertIn("crates/core/src/bin/sales_fixture/unix_slot.rs", files)
            self.assertNotIn("crates/api/src/main.rs", files)
            self.assertEqual(
                {name for name in files if not name.startswith(("crates/core/src/", "examples/demos/"))},
                {core.DOCKERFILE, *core.INPUTS},
            )
            self.assertIn("examples/demos/workflow.json", files)
            self.assertEqual(command[command.index("--network") + 1], "default")
            self.assertEqual(kwargs["timeout"], core.CORE_BUILD_TIMEOUT_SECONDS)
            Path(command[command.index("--iidfile") + 1]).write_text("sha256:core\n")

        with patch.object(check.subprocess, "run", side_effect=fake_build):
            self.assertEqual(core.build_core(), "sha256:core")
            stdout = StringIO()
            with redirect_stdout(stdout):
                runpy.run_path(str(check.ROOT / "scripts/build_preview_core.py"), run_name="__main__")
            self.assertEqual(stdout.getvalue(), "sha256:core\n")

    def test_docker_invocation_disables_network_and_cleans_up_on_timeout(self) -> None:
        with patch.object(check.subprocess, "run") as run, \
             patch.object(check.subprocess, "check_output", return_value="134217728 134217728 1000000000 32\n"):
            check.run_worker("sha256:fixture", b"fixture")
            creation, execution, cleanup = run.call_args_list
            command = creation.args[0]
            self.assertIn("--read-only", command)
            self.assertEqual(command[command.index("--network") + 1], "none")
            for flag, value in (("--memory", "128m"), ("--memory-swap", "128m"),
                                ("--cpus", "1"), ("--pids-limit", "32")):
                self.assertEqual(command[command.index(flag) + 1], value)
            self.assertNotIn("--mount", command)
            for name in check.PROXY_VARIABLES:
                self.assertIn(f"{name}=", command)
                self.assertIn(f"{name.lower()}=", command)
            name = command[command.index("--name") + 1]
            self.assertEqual(creation.kwargs["timeout"], 120)
            self.assertEqual(execution.kwargs["timeout"], check.CONTAINER_OPERATION_TIMEOUT)
            self.assertEqual(execution.args[0], ["docker", "start", "--attach", "--interactive", name])
            self.assertEqual(cleanup.args[0], ["docker", "rm", "--force", name])
            self.assertEqual(cleanup.kwargs["timeout"], check.CONTAINER_CLEANUP_TIMEOUT)

            run.reset_mock()
            run.side_effect = [
                CompletedProcess([], 0),
                TimeoutExpired("docker", check.CONTAINER_OPERATION_TIMEOUT),
                CompletedProcess([], 0),
            ]
            with self.assertRaises(TimeoutExpired):
                check.run_worker("sha256:fixture", b"", probe=True)
            created = run.call_args_list[0].args[0]
            self.assertIn("--entrypoint", created)
            self.assertEqual(
                run.call_args.args[0],
                ["docker", "rm", "--force", created[created.index("--name") + 1]],
            )

    def test_refuses_to_start_a_container_with_unverified_resource_limits(self) -> None:
        expected = ["134217728", "134217728", "1000000000", "32"]
        for index, value in enumerate(["0", "-1", "0", "0"]):
            observed = expected.copy()
            observed[index] = value
            with self.subTest(field=index), \
                 patch.object(check.subprocess, "run") as run, \
                 patch.object(check.subprocess, "check_output", return_value=" ".join(observed)):
                with self.assertRaisesRegex(AssertionError, "resource limits differ"):
                    check.run_worker("sha256:fixture", b"fixture")
                self.assertEqual([call.args[0][1] for call in run.call_args_list], ["create", "rm"])

    def test_admitted_container_verifies_its_reservation_before_use(self) -> None:
        admission = check.MemoryAdmission(73)
        limits = "134217728 134217728 1000000000 32\n"
        with patch.object(check.subprocess, "run") as run, patch.object(check.subprocess, "check_output") as output:
            output.side_effect = [limits, "134217728\n"]
            with check.prepared_container("synthetic-worker", ["sha256:fixture"], admission=admission) as name:
                self.assertEqual(name, "synthetic-worker")
                self.assertIn(admission.container_args()[1], run.call_args.args[0])
                self.assertEqual(run.call_args.kwargs["pass_fds"], (73,))
            self.assertEqual(run.call_args.args[0][1], "rm")

            run.reset_mock()
            output.side_effect = [limits, "<no value>\n"]
            with self.assertRaisesRegex(AssertionError, "did not record the preview memory reservation"):
                self.enterContext(check.prepared_container("synthetic-worker", ["sha256:fixture"],
                                                          admission=admission))
            self.assertEqual([call.args[0][1] for call in run.call_args_list], ["create", "rm"])

    def test_memory_probe_requires_a_kernel_oom_after_the_fixture_starts(self) -> None:
        created = CompletedProcess([], 0)
        started = b"memory fixture started\n"
        with patch.object(check.subprocess, "run") as run, patch.object(check.subprocess, "check_output") as output:
            limits = "33554432 33554432 1000000000 32\n"
            run.side_effect = [created, CompletedProcess([], 137, started), created]
            output.side_effect = [limits, b"true 137\n"]
            self.assertIn("32 MiB", check.verify_memory_limit("sha256:fixture"))
            create, start, cleanup = [call.args[0] for call in run.call_args_list]
            name = create[create.index("--name") + 1]
            for flag in ("--memory", "--memory-swap"):
                self.assertEqual(create[create.index(flag) + 1], "32m")
            self.assertIn("none", create)
            self.assertEqual(start, ["docker", "start", "--attach", name])
            self.assertEqual(cleanup, ["docker", "rm", "--force", name])

            for exit_code, stdout, state in (
                (0, started, b"false 0"),
                (137, b"", b"true 137"),
                (137, started, b"false 137"),
            ):
                with self.subTest(exit_code=exit_code, stdout=stdout, state=state):
                    run.side_effect = [created, CompletedProcess([], exit_code, stdout), created]
                    output.side_effect = [limits, state]
                    with self.assertRaisesRegex(AssertionError, "expected memory-limit termination"):
                        check.verify_memory_limit("sha256:fixture")
                    self.assertEqual(run.call_args.args[0][1:3], ["rm", "--force"])

    def test_qualification_requires_every_check(self) -> None:
        driver = Path("/synthetic/sales_fixture")
        expected = check.RESPONSE + (check.ROOT / "quality/demo-result.json").read_bytes()
        success = CompletedProcess([], 0, expected, b"")
        summary = CompletedProcess([], 0, check.SUMMARY_RESPONSE + json.dumps({
            "source_sha256": sha256(check.SUMMARY_INPUT).hexdigest(), "source_lines": [2, 3],
            "csv_contract": "synthetic-sales-csv-v1", "rows": 2, "currency": "MXN", "total": "0.09",
        }).encode(), b"")
        workbook = fixture_workbook()
        xlsx_fields = {
            "source_sha256": sha256(workbook).hexdigest(), "worksheet": "Sales", "source_rows": [2, 3],
            "xlsx_contract": "synthetic-sales-xlsx-v1", "rows": 2, "currency": "MXN", "total": "0.09",
        }
        xlsx_summary = CompletedProcess([], 0, check.XLSX_RESPONSE + json.dumps(xlsx_fields).encode(), b"")
        formula = CompletedProcess([], 1, b"", b"sales XLSX formula cells are unsupported")
        rejected = CompletedProcess([], 1, b"", b"invalid sales worker request header")
        isolated = CompletedProcess([], 0, b"fixture worker isolation verified\n", b"")
        mismatch = CompletedProcess([], 0, b"unexpected", b"")
        with patch.object(check, "build_image", return_value="sha256:fixture"), \
             patch.object(check, "run_worker") as run, \
             patch.object(check, "verify_memory_limit", return_value="verified fixture limit") as limit, \
             patch.object(check, "run_socket_workflow") as slot, \
             patch.object(check, "run_xlsx_socket") as xlsx_slot:
            run.side_effect = [success, summary, xlsx_summary, formula, rejected, isolated]
            report = check.qualify(driver)
            self.assertEqual(report["status"], "passed")
            self.assertEqual(report["memory_pressure"], "verified fixture limit")
            limit.assert_called_once_with("sha256:fixture")
            slot.assert_called_once_with("sha256:fixture", driver, success.stdout[len(check.RESPONSE):])
            xlsx_slot.assert_called_once_with("sha256:fixture", driver, workbook, xlsx_fields)
            for results, reason in (
                ([mismatch], "diverged"),
                ([success, mismatch], "invalid summary frame"),
                ([success, CompletedProcess([], 0, check.SUMMARY_RESPONSE + b'{}', b"")], "wrong summary"),
                ([success, summary, mismatch], "invalid summary frame"),
                ([success, summary, xlsx_summary, mismatch], "did not reject an XLSX formula cache"),
                ([success, summary, xlsx_summary, formula, mismatch], "did not reject an unframed request"),
                ([success, summary, xlsx_summary, formula, rejected, mismatch], "did not complete"),
            ):
                with self.subTest(reason=reason), self.assertRaisesRegex(AssertionError, reason):
                    run.side_effect = results
                    check.qualify(driver)

    def test_direct_qualification_command_resolves_its_fixture_imports(self) -> None:
        command = [sys.executable, str(check.ROOT / "scripts/check_fixture_container.py"), "--help"]
        result = run(command, check=True, capture_output=True)
        self.assertIn(b"path to the built Rust sales fixture driver", result.stdout)

    def test_rust_xlsx_socket_receives_the_selected_bytes_and_checks_the_result(self) -> None:
        driver = Path("/synthetic/sales_fixture")
        endpoint = Path("/synthetic/job.sock")
        expected = {"total": "0.09"}
        with patch.object(check, "isolated_worker_slot", return_value=nullcontext(endpoint)), \
             patch.object(check.subprocess, "check_output", return_value=b'{"total":"0.09"}') as call:
            check.run_xlsx_socket("sha256:fixture", driver, b"workbook", expected)
            call.assert_called_once_with(
                [driver, "summarize-xlsx", "isolated", endpoint], input=b"workbook", timeout=20,
            )
            call.return_value = b'{"total":"1.00"}'
            with self.assertRaisesRegex(AssertionError, "expected evidence"):
                check.run_xlsx_socket("sha256:fixture", driver, b"workbook", expected)

    def test_socket_workflow_verifies_read_only_mount_preview_journal_and_replay(self) -> None:
        driver = Path("/synthetic/sales_fixture")
        reviewed = b"reviewed preview"
        commands = {}
        invalid_operation = None

        def verify(args, **kwargs):
            operation = args[1]
            if operation == "inspect" and "HostConfig.Memory" in args[3]:
                self.assertEqual(args[-1], commands["name"])
                return "134217728 134217728 1000000000 32\n"
            if operation == invalid_operation:
                return {
                    "inspect": b"[]", "isolated": b"wrong", "wait": b"1", "history": b"[]",
                    "replay-run": b"wrong",
                }[operation]
            if operation == "inspect":
                return json.dumps([{"Type": "bind", "Source": str(commands["slot"]),
                                    "Destination": "/ipc", "RW": False}]).encode()
            if operation == "isolated":
                self.assertEqual(args[2], commands["slot"] / "job.sock")
                self.assertEqual(args[3], commands["slot"].parent / "artifacts")
                return reviewed
            if operation == "history":
                return json.dumps([{"id": 1, "status": "succeeded",
                                    "artifact_id": sha256(reviewed).hexdigest()}]).encode()
            if operation == "replay-run":
                self.assertEqual(args[-1], "1")
                return reviewed
            self.assertEqual(operation, "wait")
            return b"0\n"

        def run(args, **kwargs):
            if args[1] == "create":
                mount = args[args.index("--mount") + 1]
                prefix, suffix = "type=bind,src=", ",dst=/ipc,readonly"
                self.assertTrue(mount.startswith(prefix) and mount.endswith(suffix))
                commands["slot"] = Path(mount[len(prefix):-len(suffix)]).resolve()
                self.assertEqual(args[args.index("--network") + 1], "none")
                self.assertEqual(args[args.index("--log-driver") + 1], "none")
                self.assertEqual(args[args.index("--user") + 1], "1000:1000")
                commands["name"] = args[args.index("--name") + 1]
            elif args[1] == "start":
                self.assertEqual(args, ["docker", "start", commands["name"]])
            else:
                self.assertEqual(args, ["docker", "rm", "--force", commands["name"]])
                self.assertTrue(kwargs["check"])
                commands["removed"] = True
            return CompletedProcess(args, 0)

        with patch.object(check.os, "geteuid", return_value=1000), \
             patch.object(check.os, "getegid", return_value=1000), \
             patch.object(check.subprocess, "run", side_effect=run), \
             patch.object(check.subprocess, "check_output", side_effect=verify):
            check.run_socket_workflow("sha256:fixture", driver, reviewed)
            self.assertTrue(commands["removed"])
            for operation, reason in (
                ("inspect", "read-only"), ("isolated", "finish"), ("wait", "finish"),
                ("history", "journal"), ("replay-run", "replayed"),
            ):
                with self.subTest(operation=operation), self.assertRaisesRegex(AssertionError, reason):
                    invalid_operation = operation
                    commands["removed"] = False
                    check.run_socket_workflow("sha256:fixture", driver, reviewed)
                self.assertTrue(commands["removed"])

    def test_socket_workflow_requires_a_non_root_host_user(self) -> None:
        with patch.object(check.os, "geteuid", return_value=0), \
             self.assertRaisesRegex(SystemExit, "non-root Docker user"):
            check.run_socket_workflow("sha256:fixture", Path("/synthetic/driver"), b"reviewed")

    def test_worker_slot_mount_quotes_commas_and_literal_quotes_in_the_path(self) -> None:
        with TemporaryDirectory() as parent:
            slot = Path(parent) / 'slot,with "quotes"'
            slot.mkdir(mode=0o700)
            with patch.object(check.os, "geteuid", return_value=1000), \
                 patch.object(check, "prepared_container", return_value=nullcontext("synthetic-id")) as create, \
                 patch.object(check, "verify_socket_mount") as verify, \
                 patch.object(check.subprocess, "run"), \
                 patch.object(check.subprocess, "check_output", return_value=b"0\n"):
                with check.isolated_worker_slot("sha256:fixture", slot) as endpoint:
                    self.assertEqual(endpoint, slot / "job.sock")
            options = create.call_args.args[1]
            mount = options[options.index("--mount") + 1]
            self.assertEqual(next(csv.reader([mount])), ["type=bind", f"src={slot}", "dst=/ipc", "readonly"])
            verify.assert_called_once_with("synthetic-id", slot, None)

    def test_socket_workflow_removes_the_named_container_on_provisioning_timeout(self) -> None:
        with patch.object(check.os, "geteuid", return_value=1000), \
             patch.object(check.subprocess, "run") as run:
            run.side_effect = [TimeoutExpired("docker", 120), CompletedProcess([], 0)]
            with self.assertRaises(TimeoutExpired):
                check.run_socket_workflow("sha256:fixture", Path("/synthetic/driver"), b"reviewed")
            started = run.call_args_list[0].args[0]
            self.assertEqual(run.call_args.args[0],
                             ["docker", "rm", "--force", started[started.index("--name") + 1]])
            self.assertFalse(run.call_args.kwargs["check"])
