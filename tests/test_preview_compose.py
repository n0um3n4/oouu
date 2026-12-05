"""Cover Compose preview prerequisites, isolation evidence and cleanup."""

from contextlib import nullcontext, redirect_stdout
from errno import ENOSPC
from io import StringIO
import json
import os
from pathlib import Path
from runpy import run_path
import sqlite3
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from scripts import check_preview_compose as check
from scripts import launch_preview as launcher
from scripts.check_fixture_container import MemoryAdmission


class PreviewComposeTests(unittest.TestCase):
    def test_requires_a_non_root_local_engine(self) -> None:
        with patch.object(check.sys, "platform", "linux"), \
             patch.object(check.os, "geteuid", return_value=1000) as uid, \
             patch.object(check.os, "getegid", return_value=1001), \
             patch.object(check.subprocess, "check_output", return_value="unix:///test/docker.sock\n") as inspect:
            with patch.dict(os.environ, {}, clear=True):
                self.assertEqual(
                    check.require_local_docker(), check.LocalDocker("1000:1001", "unix:///test/docker.sock"),
                )
                inspect.assert_called_once()
            with patch.dict(os.environ, {"DOCKER_CONTEXT": "local", "DOCKER_HOST": "ssh://ignored.invalid"}):
                self.assertEqual(check.require_local_docker().endpoint, "unix:///test/docker.sock")
                self.assertEqual(inspect.call_count, 2)
            with patch.dict(os.environ, {"DOCKER_HOST": "ssh://example.invalid"}, clear=True):
                with self.assertRaisesRegex(SystemExit, "local Docker Unix socket"):
                    check.require_local_docker()
                uid.return_value = 0
                with self.assertRaisesRegex(SystemExit, "non-root"):
                    check.require_local_docker()
            with patch.object(check.sys, "platform", "win32"):
                uid.reset_mock()
                with self.assertRaisesRegex(SystemExit, "non-root Linux"):
                    check.require_local_docker()
                uid.assert_not_called()
            uid.return_value = 1000
            inspect.side_effect = FileNotFoundError("docker")
            with patch.dict(os.environ, {}, clear=True), self.assertRaisesRegex(SystemExit, "Install Docker"):
                check.require_local_docker()

    def test_preflight_requires_the_engine_limits_and_requested_compose_plugin(self) -> None:
        env = {"DOCKER_HOST": "unix:///synthetic/docker.sock"}
        supported = "linux x86_64 fixture-version 2 true true true true 1073741824\n"
        with patch.object(check.subprocess, "check_output") as run:
            run.side_effect = [supported, "fixture-compose\n"]
            report = check.require_worker_host(env, compose=True)
            self.assertEqual(report["engine_version"], "fixture-version")
            self.assertEqual(report["compose_version"], "fixture-compose")
            self.assertEqual(report["engine_memory_bytes"], 1073741824)
            self.assertEqual(report["required_container_memory_bytes"], 256 * 1024**2)
            self.assertTrue(all(call.kwargs["env"] == env for call in run.call_args_list))
            self.assertEqual(run.call_args_list[1].args[0], ["docker", "compose", "version", "--short"])
            run.reset_mock(side_effect=True)
            run.return_value = supported
            report = check.require_worker_host(env, compose=False)
            self.assertNotIn("compose_version", report)
            self.assertEqual(report["required_container_memory_bytes"], 128 * 1024**2)
            run.assert_called_once()

            for result, message in (
                ([supported.replace("linux", "windows", 1)], "Linux containers"),
                (["linux x86_64 fixture-version 2 false false true false 1073741824"],
                 "memory limits, swap limits, process limits"),
                (["malformed"], "Start your local Docker engine"),
                ([supported.replace("1073741824", "unknown")], "usable memory capacity"),
                ([subprocess.TimeoutExpired("docker", 5)], "Start your local Docker engine"),
                ([supported, ""], "Install Docker Compose"),
                ([supported, subprocess.CalledProcessError(1, "docker compose")], "Install Docker Compose"),
            ):
                run.side_effect = result
                with self.subTest(message=message), self.assertRaisesRegex(SystemExit, message):
                    check.require_worker_host(env, compose=True)

    def test_preflight_admits_the_envelope_that_fits_reported_engine_memory(self) -> None:
        env = {"DOCKER_HOST": "unix:///synthetic/docker.sock"}
        for compose, required_mib in ((False, 128), (True, 256)):
            with self.subTest(compose=compose), patch.object(check.subprocess, "check_output") as output:
                docker_info = "linux x86_64 fixture-version 2 true true true true"
                required = required_mib * 1024**2
                output.return_value = f"{docker_info} {required - 1}\n"
                with self.assertRaisesRegex(SystemExit, f"needs at least {required_mib} MiB"):
                    check.require_worker_host(env, compose=compose)
                output.assert_called_once()
                self.assertIn("{{.MemTotal}}", output.call_args.args[0][-1])

                output.side_effect = [f"{docker_info} {required}\n", "fixture-compose\n"]
                report = check.require_worker_host(env, compose=compose)
                self.assertEqual(report["engine_memory_bytes"], required)
                self.assertEqual(report["required_container_memory_bytes"], required)

    def test_compose_refuses_insufficient_engine_memory_before_building_images(self) -> None:
        engine = check.LocalDocker("1000:1001", "unix:///synthetic/docker.sock")
        with patch.object(check, "require_local_docker", return_value=engine), \
             patch.object(check.subprocess, "check_output",
                          return_value="linux x86_64 fixture-version 2 true true true true 134217728\n"), \
             patch.object(check, "build_core") as core, patch.object(check, "build_image") as worker:
            with self.assertRaisesRegex(SystemExit, "needs at least 256 MiB"):
                check.qualify()
            core.assert_not_called()
            worker.assert_not_called()

    def test_preflight_cli_reports_only_the_requested_scope(self) -> None:
        engine = check.LocalDocker("1000:1001", "unix:///synthetic/docker.sock")
        with patch.object(check, "require_local_docker", return_value=engine), \
             patch.object(check, "require_worker_host", return_value={"status": "passed"}) as preflight, \
             patch.object(check, "qualify", return_value={"mode": "fixture"}) as qualify:
            for mode in ("engine", "compose"):
                with patch.object(sys, "argv", ["check_preview_compose", "--preflight", mode]), \
                     redirect_stdout(StringIO()) as output:
                    check.main()
                preflight.assert_called_with(engine.environment(), compose=mode == "compose")
                self.assertEqual(json.loads(output.getvalue()), {"status": "passed"})
            qualify.assert_not_called()
            with patch.object(sys, "argv", ["check_preview_compose"]), redirect_stdout(StringIO()) as output:
                check.main()
            self.assertEqual(json.loads(output.getvalue()), {"mode": "fixture"})

    def test_verifies_exit_status_mounts_and_isolation_settings(self) -> None:
        env = {"DOCKER_HOST": "unix:///synthetic/docker.sock"}
        mounts = [("bind", "/synthetic/ipc", "/ipc", False)]
        raw_mounts = json.dumps([{"Type": "bind", "Source": "/synthetic/ipc",
                                  "Destination": "/ipc", "RW": False}])
        good = f'none true 1000:1001 ["ALL"]\n{raw_mounts}\n'
        with patch.object(check.subprocess, "check_output") as output:
            output.side_effect = [b"0\n", good]
            check.verify_service("worker", "1000:1001", mounts, env)
            self.assertEqual(output.call_args_list[0].kwargs["timeout"], check.CONTAINER_OPERATION_TIMEOUT)
            self.assertTrue(all(call.kwargs["env"] == env for call in output.call_args_list))
            for results, reason in (
                ([b"1\n"], "exit successfully"),
                ([b"0\n", good.replace("none", "bridge", 1)], "isolation settings"),
                ([b"0\n", good.replace("false", "true", 1)], "unexpected directory"),
            ):
                with self.subTest(reason=reason), self.assertRaisesRegex(AssertionError, reason):
                    output.side_effect = results
                    check.verify_service("worker", "1000:1001", mounts, env)

    def test_fresh_replay_receives_only_the_artifact_directory(self) -> None:
        artifacts = Path("/synthetic/artifacts")
        env = {"DOCKER_HOST": "unix:///synthetic/docker.sock"}
        admission = MemoryAdmission(73)
        with patch.object(check, "admit_memory", return_value=nullcontext(admission)) as reserve, \
             patch.object(check, "prepared_container", return_value=nullcontext()) as create, \
             patch.object(check.subprocess, "check_output", return_value=b"reviewed") as start:
            self.assertEqual(check.replay_preview("sha256:core", "sha256:worker", artifacts, "1000:1001", env),
                             b"reviewed")
            name, options = create.call_args.args
            self.assertEqual(create.call_args.kwargs["env"], env)
            self.assertEqual(create.call_args.kwargs["admission"], admission)
            reserve.assert_called_once_with("sha256:worker", env, 128 * 1024**2)
            self.assertEqual(options, [
                "--user", "1000:1001", "--mount", "type=bind,src=/synthetic/artifacts,dst=/artifacts",
                "sha256:core", "replay-run", "/artifacts", "1",
            ])
            start.assert_called_once_with(
                ["docker", "start", "--attach", name], timeout=check.CONTAINER_OPERATION_TIMEOUT, env=env,
            )

    def test_tears_down_only_its_project_after_success_or_failure(self) -> None:
        reviewed = (check.ROOT / "quality/demo-result.json").read_bytes()
        engine = check.LocalDocker("1000:1001", "unix:///synthetic/docker.sock")
        unverified = {"DOCKER_CONTEXT": "remote", "BUILDX_BUILDER": "remote-builder"}
        admission = MemoryAdmission(73)
        with patch.dict(os.environ, unverified, clear=True), \
             patch.object(check, "require_local_docker", return_value=engine), \
             patch.object(check, "require_worker_host") as preflight, \
             patch.object(check, "build_core", return_value="sha256:core") as build_core, \
             patch.object(check, "build_image", return_value="sha256:worker") as build_worker, \
             patch.object(check, "admit_memory", return_value=nullcontext(admission)) as headroom, \
             patch.object(check, "verify_service") as verify, \
             patch.object(check, "replay_preview", return_value=reviewed) as replay, \
             patch.object(check.subprocess, "run") as run, \
             patch.object(check.subprocess, "check_output") as output:
            limits = "134217728 134217728 1000000000 32\n"
            reservation = "134217728\n"

            def replay_after_cleanup(*_args):
                self.assertEqual(run.call_args.args[0][-3:], ["down", "--timeout", "2"])
                return reviewed

            replay.side_effect = replay_after_cleanup
            output.side_effect = ["core-id\n", "worker-id\n", limits, reservation, limits, reservation]
            self.assertEqual(check.qualify()["status"], "passed")
            create, start_core, start_worker, down = run.call_args_list
            project = create.args[0][:-4]
            self.assertEqual(down.args[0][:-3], project)
            self.assertEqual(down.kwargs["timeout"], check.CONTAINER_CLEANUP_TIMEOUT)
            self.assertEqual(start_core.args[0], ["docker", "start", "core-id"])
            self.assertEqual(start_worker.args[0], ["docker", "start", "worker-id"])
            self.assertEqual(start_worker.kwargs["timeout"], 30)
            self.assertIn("--no-build", create.args[0])
            self.assertEqual(create.kwargs["pass_fds"], (admission.lock_fd,))
            docker_env = {"DOCKER_HOST": engine.endpoint}
            preflight.assert_called_once_with(docker_env, compose=True)
            build_core.assert_called_once_with(check.ROOT, env=docker_env)
            build_worker.assert_called_once_with(check.ROOT, env=docker_env)
            headroom.assert_called_once_with("sha256:worker", docker_env, 256 * 1024**2)
            env = create.kwargs["env"]
            self.assertEqual(env["DOCKER_HOST"], engine.endpoint)
            self.assertEqual(env["OOUU_PREVIEW_MEMORY_BYTES"], "134217728")
            self.assertEqual(start_core.kwargs["env"], docker_env)
            self.assertEqual(start_worker.kwargs["env"], docker_env)
            self.assertEqual(start_core.kwargs["stdout"], subprocess.DEVNULL)
            self.assertEqual(start_worker.kwargs["stdout"], subprocess.DEVNULL)
            self.assertEqual([call.args[0][-1] for call in output.call_args_list[-4:]],
                             ["core-id", "core-id", "worker-id", "worker-id"])
            self.assertTrue(unverified.keys().isdisjoint(env))
            ipc = env["OOUU_PREVIEW_IPC"]
            artifacts = env["OOUU_PREVIEW_ARTIFACTS"]
            self.assertFalse(Path(ipc).parent.exists())
            verify.assert_any_call("core-id", "1000:1001",
                                   [("bind", ipc, "/ipc", True),
                                    ("bind", artifacts, "/artifacts", True)], docker_env)
            verify.assert_any_call("worker-id", "1000:1001", [("bind", ipc, "/ipc", False)], docker_env)
            replay.assert_called_once_with("sha256:core", "sha256:worker", Path(artifacts), "1000:1001", docker_env)

            output.side_effect = ["core-id\n", "worker-id\n", limits, reservation, limits, reservation]
            replay.side_effect = None
            replay.return_value = b"wrong"
            with self.assertRaisesRegex(AssertionError, "did not replay"):
                check.qualify()
            self.assertEqual(run.call_args.args[0][-3:], ["down", "--timeout", "2"])

            for values, message in (
                (["0 0 0 0"], "resource limits differ"),
                ([limits, "<no value>"], "did not record the preview memory reservation"),
            ):
                with self.subTest(message=message):
                    run.reset_mock()
                    output.side_effect = ["core-id\n", "worker-id\n", limits, reservation, *values]
                    with self.assertRaisesRegex(AssertionError, message):
                        check.qualify()
                    create, down = run.call_args_list
                    self.assertIn("create", create.args[0])
                    self.assertEqual(down.args[0][-3:], ["down", "--timeout", "2"])

            run.side_effect = [subprocess.TimeoutExpired("docker", 120), None]
            with self.assertRaises(subprocess.TimeoutExpired):
                check.qualify()
            self.assertEqual(run.call_args.args[0][-3:], ["down", "--timeout", "2"])

            build_core.reset_mock()
            build_worker.reset_mock()
            preflight.side_effect = SystemExit("Worker limits unavailable")
            with self.assertRaisesRegex(SystemExit, "Worker limits unavailable"):
                check.qualify()
            build_core.assert_not_called()
            build_worker.assert_not_called()

    def test_compose_declines_low_headroom_before_creating_its_project(self) -> None:
        engine = check.LocalDocker("1000:1001", "unix:///synthetic/docker.sock")
        with patch.object(check, "require_local_docker", return_value=engine), \
             patch.object(check, "require_worker_host"), \
             patch.object(check, "build_core", return_value="sha256:core"), \
             patch.object(check, "build_image", return_value="sha256:worker"), \
             patch.object(check, "admit_memory",
                          side_effect=check.MemoryAdmissionError("Free memory and try again.")), \
             patch.object(check.subprocess, "run") as compose:
            with self.assertRaisesRegex(SystemExit, "Free memory and try again"):
                check.qualify()
        compose.assert_not_called()

    def test_browser_launch_uses_verified_artifacts_and_fixed_local_arguments(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            binary = root / "target/debug/oouu-api"
            ui = root / "apps/ui/dist"
            artifacts = root / "synthetic-artifacts"
            with patch.object(launcher, "completed_artifacts", return_value=nullcontext(artifacts)) as verify, \
                 patch.object(launcher.subprocess, "run") as run, redirect_stdout(StringIO()):
                with self.assertRaisesRegex(SystemExit, "make browser-demos"):
                    launcher.launch(root)
                verify.assert_not_called()
                binary.parent.mkdir(parents=True)
                binary.touch()
                ui.mkdir(parents=True)
                run.return_value.returncode = 0
                self.assertEqual(launcher.launch(root), 0)
                verify.assert_called_once_with(root)
                run.assert_called_once_with([binary, "0", artifacts, ui, "--run-demos"], cwd=root, check=False)
                run.side_effect = KeyboardInterrupt
                self.assertEqual(launcher.launch(root), 130)

                run.side_effect = None
                entrypoint = launcher.ROOT / "scripts/launch_preview.py"
                with patch.dict(sys.modules, {"sqlite3": None}), \
                     patch.object(sys, "argv", [str(entrypoint)]), patch.object(check, "ROOT", root), \
                     patch.object(check, "completed_artifacts", return_value=nullcontext(artifacts)):
                    with self.assertRaises(SystemExit) as exit_status:
                        run_path(str(entrypoint), run_name="__main__")
                    self.assertEqual(exit_status.exception.code, 0)

    def test_demo_only_launch_uses_and_removes_its_own_journal_directory(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            binary = root / "target/debug/oouu-api"
            binary.parent.mkdir(parents=True)
            binary.touch()
            ui = root / "apps/ui/dist"
            ui.mkdir(parents=True)

            def run(args, **kwargs):
                self.assertEqual(args[:2], [binary, "0"])
                self.assertTrue(args[2].is_dir())
                self.assertEqual(args[3:], [ui, "--run-demos"])
                return subprocess.CompletedProcess(args, 0)

            with patch.object(launcher, "completed_artifacts") as compose, \
                 patch.object(launcher.subprocess, "run", side_effect=run) as execution, \
                 redirect_stdout(StringIO()):
                self.assertEqual(launcher.launch(root, demos_only=True), 0)
                compose.assert_not_called()
                self.assertFalse(execution.call_args.args[0][2].exists())

                with patch.object(launcher, "launch_imports", return_value=0) as imports:
                    self.assertEqual(launcher.launch(root, demos_only=True, imports=True), 0)
                import_root, command, state = imports.call_args.args
                self.assertEqual(import_root, root)
                self.assertEqual(command[:2], [binary, "0"])
                self.assertEqual(command[3:], [ui, "--run-demos"])
                self.assertEqual(command[2], state)
                self.assertFalse(command[2].exists())
                self.assertEqual(imports.call_args.kwargs, {"retain": False, "setup_report": None})

                with patch.object(launcher, "launch_imports", side_effect=launcher.LeaseError("Import state is busy")), \
                     self.assertRaisesRegex(SystemExit, "Import state is busy"):
                    launcher.launch(root, demos_only=True, imports=True)

                state = root / "retained demos"
                self.assertEqual(launcher.launch(root, demos_only=True, state_dir=state), 0)
                self.assertEqual(execution.call_args.args[0][2], state)
                self.assertEqual(state.stat().st_mode & 0o777, 0o700)
                self.assertEqual(launcher.launch(root, demos_only=True, state_dir=state), 0)
                self.assertTrue(state.is_dir())
                with patch.object(launcher, "launch_imports", return_value=0) as imports:
                    self.assertEqual(launcher.launch(root, demos_only=True, imports=True, state_dir=state), 0)
                self.assertEqual(imports.call_args.args[2], state)
                self.assertEqual(imports.call_args.kwargs, {"retain": True, "setup_report": None})

    def test_persistent_demo_state_requires_a_private_owned_directory(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            with self.assertRaisesRegex(SystemExit, "Select --demos-only"):
                launcher.launch(root, state_dir=root)
            with patch.object(launcher.os, "name", "nt"):
                with self.assertRaisesRegex(SystemExit, "POSIX"):
                    launcher.private_state_directory(root)
            with self.assertRaisesRegex(SystemExit, "Could not prepare"):
                launcher.private_state_directory(root / "missing" / "state")

            link = root / "linked"
            link.symlink_to(root, target_is_directory=True)
            public = root / "public"
            public.mkdir()
            public.chmod(0o755)
            for unsafe in (link, public):
                with self.subTest(unsafe=unsafe), self.assertRaisesRegex(SystemExit, "private demo state"):
                    launcher.private_state_directory(unsafe)
            with patch.object(launcher.os, "geteuid", return_value=root.stat().st_uid + 1):
                with self.assertRaisesRegex(SystemExit, "owned by the current user"):
                    launcher.private_state_directory(root)

    def test_preflight_uses_a_disposable_database_and_leaves_the_state_path_alone(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            saved = root / "runs.sqlite3"
            saved.write_bytes(b"synthetic existing journal")
            report = launcher.probe_state(root)
            self.assertEqual(report["journal_mode"], "wal")
            self.assertGreater(report["available_bytes"], 0)
            self.assertEqual(list(root.iterdir()), [saved])
            self.assertEqual(saved.read_bytes(), b"synthetic existing journal")

            selected = root / "new state"
            args = [str(launcher.ROOT / "scripts/launch_preview.py"), "--preflight", "--demos-only",
                    "--state-dir", str(selected)]
            output = StringIO()
            with patch.object(sys, "argv", args), patch.object(check, "require_local_docker") as docker, \
                 patch.object(launcher.subprocess, "run") as run, redirect_stdout(output):
                run_path(args[0], run_name="__main__")
            self.assertEqual(json.loads(output.getvalue())["loopback"], "passed")
            self.assertFalse(selected.exists())
            self.assertEqual(list(root.iterdir()), [saved])
            docker.assert_not_called()
            run.assert_not_called()

    def test_setup_reports_docker_evidence_even_when_storage_is_blocked(self) -> None:
        engine = check.LocalDocker("1000:1000", "unix:///synthetic/docker.sock")
        details = {
            "engine_version": "28.5.2", "engine_memory_bytes": 536_870_912,
            "required_container_memory_bytes": 134_217_728,
        }
        models = {"status": "blocked", "action": "Choose a private model directory."}
        with TemporaryDirectory() as directory, \
             patch.object(launcher, "probe_state", side_effect=SystemExit("Free space for OOUU.")), \
             patch.object(launcher, "require_local_docker", return_value=engine), \
             patch.object(launcher, "require_worker_host", return_value={**details, "scope": "synthetic"}) as check_host:
            self.assertEqual(launcher.setup_report(Path(directory), models), {
                "schema_version": 1,
                "storage": {"status": "blocked", "action": "Free space for OOUU."},
                "docker": {"status": "passed", "details": details},
                "model_storage": models,
            })
            check_host.assert_called_once_with(engine.environment(), compose=False)

    def test_setup_launches_bundled_demos_when_the_local_docker_check_is_blocked(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            binary = root / "target/debug/oouu-api"
            binary.parent.mkdir(parents=True)
            binary.touch()
            ui = root / "apps/ui/dist"
            ui.mkdir(parents=True)
            with patch.object(launcher, "completed_artifacts") as compose, \
                 patch.object(launcher, "launch_imports") as imports, \
                 patch.object(launcher, "require_local_docker", side_effect=SystemExit("Install local Docker.")), \
                 patch("scripts.model_storage.which", return_value="/usr/bin/setpriv"), \
                 patch.object(launcher.subprocess, "run") as run, redirect_stdout(StringIO()):
                run.return_value.returncode = 0
                destination = root / "models"
                self.assertEqual(launcher.launch(root, setup=True, model_directory=destination), 0)
                (command,), options = run.call_args
                self.assertEqual(command, [binary, "0", command[2], ui, "--run-demos", "--setup-report"])
                self.assertFalse(command[2].exists())
                payload = json.loads(options["input"])
                self.assertEqual(payload["storage"]["status"], "passed")
                self.assertGreater(payload["storage"]["details"]["available_bytes"], 0)
                self.assertEqual(payload["docker"], {"status": "blocked", "action": "Install local Docker."})
                self.assertEqual(payload["model_storage"]["details"]["directory"], str(destination))
                compose.assert_not_called()
                imports.assert_not_called()

                imports.return_value = 0
                state = root / "retained preview"
                self.assertEqual(launcher.launch(root, setup=True, imports=True, state_dir=state,
                                                 model_directory=destination), 0)
                imports.assert_called_once()
                self.assertEqual(imports.call_args.args, (root, [binary, "0", state, ui, "--run-demos"], state))
                self.assertTrue(imports.call_args.kwargs["retain"])
                combined = json.loads(imports.call_args.kwargs["setup_report"])
                self.assertEqual(combined["model_storage"]["details"]["directory"], str(destination))
                run.assert_called_once()
            with self.assertRaisesRegex(SystemExit, "Select --setup"):
                launcher.launch(root, demos_only=True, model_directory=root / "unused")
            self.assertFalse((root / "unused").exists())

    def test_preflight_checks_only_the_selected_docker_requirements(self) -> None:
        with TemporaryDirectory() as directory, \
             patch.object(launcher, "require_local_docker", return_value=check.LocalDocker("1000:1000", "unix:///test/docker.sock")), \
             patch.object(launcher, "require_worker_host", return_value={"status": "passed"}) as engine:
            root = Path(directory)
            for demos_only, imports in [(True, True), (False, False)]:
                engine.reset_mock()
                result = launcher.preflight(demos_only=demos_only, state_dir=None, imports=imports)
                self.assertEqual(result["docker"], {"status": "passed"})
                self.assertEqual(engine.call_args.args[0]["DOCKER_HOST"], "unix:///test/docker.sock")
                self.assertEqual(engine.call_args.kwargs, {"compose": not demos_only})
            with self.assertRaisesRegex(SystemExit, "Select --demos-only"):
                launcher.preflight(demos_only=False, state_dir=root, imports=False)

    def test_preflight_reports_storage_and_loopback_failures(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            link = root / "linked"
            link.symlink_to(root, target_is_directory=True)
            with self.assertRaisesRegex(SystemExit, "private demo state"):
                launcher.probe_state(link)
            with self.assertRaisesRegex(SystemExit, "writable local directory"):
                launcher.probe_state(root / "missing" / "state")
            with patch.object(launcher, "TemporaryDirectory", side_effect=OSError(ENOSPC, "synthetic full")), \
                 self.assertRaisesRegex(SystemExit, "Free space"):
                launcher.probe_state(root)
            full = sqlite3.OperationalError("synthetic full during write")
            full.sqlite_errorcode = sqlite3.SQLITE_FULL
            for error, message in [(full, "Free space"), (sqlite3.OperationalError("synthetic I/O"), "writable local directory")]:
                with patch.object(sqlite3, "connect", side_effect=error), \
                     self.assertRaisesRegex(SystemExit, message):
                    launcher.probe_state(root)
            database = sqlite3.connect(":memory:")
            with patch.object(sqlite3, "connect", return_value=database), \
                 self.assertRaisesRegex(SystemExit, "supports SQLite WAL"):
                launcher.probe_state(root)
            with patch.dict(sys.modules, {"sqlite3": None}), \
                 self.assertRaisesRegex(SystemExit, "Python build with SQLite support"):
                launcher.probe_state(root)
            with patch.object(launcher.socket, "socket", side_effect=PermissionError), \
                 self.assertRaisesRegex(SystemExit, "loopback interface"):
                launcher.preflight(demos_only=True, state_dir=root, imports=False)
            self.assertEqual(list(root.iterdir()), [link])
