"""Test the deterministic smoke-check boundaries without running a model."""

from errno import ENOSPC
from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess
import sys
import tarfile
from tempfile import TemporaryDirectory
from time import monotonic, sleep
from types import SimpleNamespace
import unittest
from unittest.mock import call, patch

from scripts import smoke_local_model as smoke


class LocalModelSmokeTests(unittest.TestCase):
    def setUp(self) -> None:
        temp_root = self.enterContext(TemporaryDirectory())
        self.enterContext(patch.dict(os.environ, {"TMPDIR": temp_root}))
        self.which = self.enterContext(
            patch.object(smoke, "which", side_effect=lambda name, **_: f"/usr/bin/{name}")
        )

    def test_checks_pinned_size_and_hash(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / "synthetic"
            staged = root / "verified"
            path.write_bytes(b"abc")
            digest = sha256(b"abc").hexdigest()
            smoke.stage_artifact(path, staged, 3, digest)
            self.assertEqual(staged.read_bytes(), b"abc")
            self.assertEqual(staged.stat().st_mode & 0o777, 0o400)
            with self.assertRaisesRegex(ValueError, "byte length"):
                smoke.stage_artifact(path, root / "wrong-length", 4, digest)
            with self.assertRaisesRegex(ValueError, "SHA-256"):
                smoke.stage_artifact(path, root / "wrong-digest", 3, "0" * 64)
            with self.assertRaisesRegex(ValueError, "must be a regular file"):
                smoke.stage_artifact(Path(os.devnull), root / "special-file", 3, digest)

    def test_staging_rejects_a_source_that_shrank_or_grew_after_stat(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / "synthetic"
            path.write_bytes(b"abc")
            mode = path.stat().st_mode
            for size in (2, 4):
                apparent = SimpleNamespace(st_mode=mode, st_size=size)
                with patch.object(smoke.os, "fstat", return_value=apparent), \
                     self.assertRaisesRegex(ValueError, "changed from the pinned byte length"):
                    smoke.stage_artifact(path, root / f"copy-{size}", size, sha256(b"abc").hexdigest())

    def test_grades_generated_text_and_ignores_the_answer_in_the_prompt(self) -> None:
        self.assertEqual(smoke.first_answer(smoke.PROMPT + " Cherry.\n"), "cherry")
        for output in (smoke.PROMPT, "cherry", smoke.PROMPT + " 123"):
            with self.subTest(output=output), self.assertRaises(ValueError):
                smoke.first_answer(output)

    def test_fixture_driver_builds_the_pinned_offline_command(self) -> None:
        def extract(directory, *, filter):
            self.assertEqual(filter, "data")
            directory.mkdir()
            (directory / "llama-completion").touch()

        def stage(source, target, size, digest):
            target.touch()

        with patch.object(smoke.platform, "system", return_value="Linux"), \
             patch.object(smoke.platform, "machine", return_value="x86_64"), \
             patch.object(smoke, "stage_artifact", side_effect=stage) as verify, \
             patch.object(smoke.tarfile, "open") as archive, \
             patch.object(smoke, "run_completion") as run:
            archive.return_value.__enter__.return_value.extractall.side_effect = extract
            run.return_value = smoke.PROMPT + " cherry"
            result = smoke.smoke(Path("backend.tar.gz"), Path("public.gguf"))
            self.assertEqual(result["qualification"], "candidate")
            self.assertEqual(result["completion_network_namespace"], "private")
            self.assertIn("--offline", run.call_args.args[0])
            command = run.call_args.args[0]
            self.assertEqual(command[:8], [
                "/usr/bin/unshare", "--map-current-user", "--net", "--",
                "/usr/bin/setpriv", "--pdeathsig", "KILL", "--",
            ])
            self.assertEqual(command[8:14], [
                sys.executable, "-I", "-S", "-c", smoke.EXEC_WITH_LIVE_PARENT, str(os.getpid()),
            ])
            self.assertEqual(self.which.call_args_list, [
                call("unshare", path=os.defpath), call("setpriv", path=os.defpath),
            ])
            self.assertEqual(Path(command[command.index("-m") + 1]).name, "model.gguf")
            (lease_fd,) = run.call_args.kwargs["pass_fds"]
            self.assertIsInstance(lease_fd, int)
            self.assertEqual(run.call_args.kwargs["environment"]["HF_HUB_OFFLINE"], "1")
            self.assertEqual(result["stdout_limit_bytes"], smoke.MAX_COMPLETION_BYTES)
            self.assertEqual(result["stderr_limit_bytes"], smoke.MAX_DIAGNOSTIC_BYTES)

            for candidate in smoke.CpuCandidate:
                with smoke.local_cpu_backend(Path("backend.tar.gz"), Path("public.gguf"),
                                             candidate=candidate) as selected:
                    self.assertEqual(selected.manifest["qualification"], "candidate")
                    self.assertTrue(selected.manifest["id"].startswith(candidate.value.split("-q4-")[0]))
                    verify.assert_called_with(Path("public.gguf"), selected.model, selected.manifest["size_bytes"],
                                              selected.manifest["sha256"])

            run.return_value = smoke.PROMPT + " banana"
            with self.assertRaisesRegex(ValueError, "expected the first answer"):
                smoke.smoke(Path("backend.tar.gz"), Path("public.gguf"))
            archive.return_value.__enter__.return_value.extractall.side_effect = None
            with self.assertRaisesRegex(ValueError, "must contain one"):
                smoke.smoke(Path("backend.tar.gz"), Path("public.gguf"))

    def test_missing_launch_tool_stops_before_staging(self) -> None:
        with (patch.object(smoke.platform, "system", return_value="Linux"),
              patch.object(smoke.platform, "machine", return_value="x86_64"),
              patch.object(smoke, "stage_artifact") as stage):
            for name, tools in [("unshare", [None]), ("setpriv", ["/usr/bin/unshare", None])]:
                self.which.side_effect = tools
                with self.subTest(name=name), self.assertRaisesRegex(ValueError, f"Install util-linux with {name}"):
                    smoke.smoke(Path("backend.tar.gz"), Path("public.gguf"))
        stage.assert_not_called()

    def test_failed_isolation_never_retries_on_the_host_network(self) -> None:
        failure = subprocess.CalledProcessError(1, ["unshare"])
        with (smoke.cpu_workspace() as workspace,
              patch.object(smoke, "run_completion", side_effect=failure) as run,
              self.assertRaisesRegex(ValueError, "user and network namespaces")):
            backend = smoke.LocalCpuBackend(Path("llama-completion"), workspace, Path("model.gguf"),
                                            {}, smoke.CpuLaunchTools.from_host())
            backend.complete(smoke.PROMPT)
        self.assertEqual(run.call_count, 1)

    def test_reports_a_completion_timeout_without_the_command(self) -> None:
        failure = subprocess.TimeoutExpired(["llama-completion", "synthetic prompt"], 40)
        with (smoke.cpu_workspace() as workspace,
              patch.object(smoke, "run_completion", side_effect=failure) as run,
              self.assertRaisesRegex(ValueError, r"^Isolated CPU completion exceeded its 40-second time limit\.$")
              as reported):
            backend = smoke.LocalCpuBackend(Path("llama-completion"), workspace, Path("model.gguf"),
                                            {}, smoke.CpuLaunchTools.from_host())
            backend.complete("synthetic prompt")
        self.assertTrue(reported.exception.__suppress_context__)
        run.assert_called_once()

    def test_activation_uses_the_verified_snapshots_after_source_replacement(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            model = root / "candidate.gguf"
            model.write_bytes(b"synthetic weights")
            executable = root / "llama-completion"
            executable.write_bytes(b"synthetic executable")
            archive = root / "backend.tar.gz"
            with tarfile.open(archive, "w:gz") as bundle:
                bundle.add(executable, arcname=executable.name)
            manifest = {"size_bytes": model.stat().st_size, "sha256": sha256(model.read_bytes()).hexdigest()}
            (root / f"{smoke.CpuCandidate.SMALL.value}.json").write_text(
                json.dumps(manifest), encoding="utf-8",
            )
            stage = smoke.stage_artifact

            def replace_source_after_staging(path, target, size, expected):
                stage(path, target, size, expected)
                replacement = path.with_suffix(".replacement")
                replacement.write_bytes(b"unverified replacement")
                replacement.replace(path)

            with patch.object(smoke, "CATALOG", root), \
                 patch.object(smoke, "BACKEND_BYTES", archive.stat().st_size), \
                 patch.object(smoke, "BACKEND_SHA256", sha256(archive.read_bytes()).hexdigest()), \
                 patch.object(smoke, "stage_artifact", side_effect=replace_source_after_staging):
                with smoke.local_cpu_backend(archive, model) as backend:
                    self.assertEqual(backend.executable.read_bytes(), b"synthetic executable")
                    self.assertEqual(backend.model.read_bytes(), b"synthetic weights")
                    self.assertEqual(archive.read_bytes(), b"unverified replacement")
                    self.assertEqual(model.read_bytes(), b"unverified replacement")
                    self.assertFalse((backend.workspace.path / "backend.tar.gz").exists())
                self.assertFalse(backend.workspace.path.exists())

    def test_backend_explains_exhausted_temporary_storage(self) -> None:
        for error, kind, message in [
            (OSError(ENOSPC, "synthetic storage limit"), ValueError, "Free temporary space"),
            (PermissionError("synthetic permission error"), PermissionError, "synthetic permission error"),
        ]:
            with patch.object(smoke, "stage_artifact", side_effect=error), \
                 self.assertRaisesRegex(kind, message):
                smoke.smoke(Path("backend.tar.gz"), Path("public.gguf"))
        with (patch.object(smoke, "cpu_workspace", side_effect=OSError(ENOSPC, "synthetic allocation limit")),
              self.assertRaisesRegex(ValueError, "Free temporary space")):
            smoke.smoke(Path("backend.tar.gz"), Path("public.gguf"))

    def run_backend(self, code: str, directory: Path = smoke.ROOT) -> str:
        return smoke.run_completion([sys.executable, "-c", code], directory=directory, environment={})

    def test_process_accepts_both_streams_at_their_byte_limits(self) -> None:
        code = (f"import os; os.write(2, b'd' * {smoke.MAX_DIAGNOSTIC_BYTES});"
                f"os.write(1, b'z' * {smoke.MAX_COMPLETION_BYTES})")
        self.assertEqual(self.run_backend(code), "z" * smoke.MAX_COMPLETION_BYTES)
        self.assertEqual(self.run_backend("import os; os.write(1, b'first\\r\\nsecond\\r')"), "first\nsecond\n")

    def test_process_rejects_output_over_either_limit(self) -> None:
        for fd, name, limit in [(1, "stdout", smoke.MAX_COMPLETION_BYTES), (2, "stderr", smoke.MAX_DIAGNOSTIC_BYTES)]:
            with self.subTest(stream=name), self.assertRaisesRegex(ValueError, f"exceeded the {name} limit"):
                self.run_backend(f"import os, time; os.write({fd}, b'x' * {limit + 1}); time.sleep(10)")

    def test_deadline_stops_a_stalled_child_with_pipes_open_or_closed(self) -> None:
        for before_sleep in ("", "import os\nos.close(1)\nos.close(2)\n"):
            with self.subTest(before_sleep=before_sleep), \
                 patch.object(smoke, "COMPLETION_TIMEOUT_SECONDS", 0.4), \
                 self.assertRaises(subprocess.TimeoutExpired):
                self.run_backend(f"{before_sleep}import time\ntime.sleep(10)")

    def test_overflow_stops_helpers_in_the_backend_process_group(self) -> None:
        with TemporaryDirectory() as directory:
            code = f"""
from pathlib import Path
import os, sys, subprocess, time
helper = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(10)'])
Path('helper.pid').write_text(str(helper.pid))
os.write(1, b'x' * {smoke.MAX_COMPLETION_BYTES + 1})
time.sleep(10)
"""
            with self.assertRaisesRegex(ValueError, "stdout limit"):
                self.run_backend(code, Path(directory))
            pid = int((Path(directory) / "helper.pid").read_text())
            status = Path(f"/proc/{pid}/stat")
            deadline = monotonic() + 2
            while True:
                try:
                    state = status.read_text().rsplit(") ", 1)[-1].split()[0]
                except (FileNotFoundError, ProcessLookupError):
                    break
                if state == "Z":
                    break
                self.assertLess(monotonic(), deadline, "the backend helper was left running")
                sleep(0.01)

    def test_failed_backend_exit_does_not_return_partial_output(self) -> None:
        with self.assertRaises(subprocess.CalledProcessError) as failure:
            self.run_backend("print('synthetic partial completion', flush=True); raise SystemExit(7)")
        self.assertEqual(failure.exception.returncode, 7)

    def test_unsupported_platform_is_reported(self) -> None:
        with patch.object(smoke.platform, "system", return_value="Other"):
            with self.assertRaisesRegex(ValueError, "requires Linux x86_64"):
                smoke.smoke(Path("backend.tar.gz"), Path("public.gguf"))

    def test_cli_reports_checked_evidence(self) -> None:
        with patch.object(smoke, "smoke", return_value={"status": "passed"}), \
             patch("sys.argv", ["smoke_local_model.py", "backend.tar.gz", "public.gguf"]), \
             patch("builtins.print") as output:
            smoke.main()
        self.assertEqual(json.loads(output.call_args.args[0]), {"status": "passed"})

    def test_direct_script_can_be_launched_outside_the_repository(self) -> None:
        result = subprocess.run([sys.executable, str(smoke.ROOT / "scripts/smoke_local_model.py"), "--help"],
                                cwd=os.environ["TMPDIR"], capture_output=True, text=True, timeout=5, check=True)
        self.assertIn("backend_archive", result.stdout)
