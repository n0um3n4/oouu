"""Test the deterministic smoke-check boundaries without running a model."""

from hashlib import sha256
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from scripts import smoke_local_model as smoke


class LocalModelSmokeTests(unittest.TestCase):
    def test_checks_pinned_size_and_hash(self) -> None:
        with TemporaryDirectory() as directory:
            path = Path(directory) / "synthetic"
            path.write_bytes(b"abc")
            digest = sha256(b"abc").hexdigest()
            smoke.check_artifact(path, 3, digest)
            with self.assertRaisesRegex(ValueError, "byte length"):
                smoke.check_artifact(path, 4, digest)
            with self.assertRaisesRegex(ValueError, "SHA-256"):
                smoke.check_artifact(path, 3, "0" * 64)

    def test_grades_generated_text_and_ignores_the_answer_in_the_prompt(self) -> None:
        self.assertEqual(smoke.first_answer(smoke.PROMPT + " Cherry.\n"), "cherry")
        for output in (smoke.PROMPT, "cherry", smoke.PROMPT + " 123"):
            with self.subTest(output=output), self.assertRaises(ValueError):
                smoke.first_answer(output)

    def test_fixture_driver_builds_the_pinned_offline_command(self) -> None:
        def extract(directory, *, filter):
            self.assertEqual(filter, "data")
            (directory / "llama-completion").touch()

        with patch.object(smoke.platform, "system", return_value="Linux"), \
             patch.object(smoke.platform, "machine", return_value="x86_64"), \
             patch.object(smoke, "check_artifact") as verify, \
             patch.object(smoke.tarfile, "open") as archive, \
             patch.object(smoke.subprocess, "run") as run:
            archive.return_value.__enter__.return_value.extractall.side_effect = extract
            run.return_value = subprocess.CompletedProcess([], 0, smoke.PROMPT + " cherry")
            result = smoke.smoke(Path("backend.tar.gz"), Path("public.gguf"))
            self.assertEqual(result["qualification"], "candidate")
            self.assertIn("--offline", run.call_args.args[0])
            self.assertEqual(run.call_args.kwargs["timeout"], 40)
            self.assertEqual(run.call_args.kwargs["env"]["HF_HUB_OFFLINE"], "1")

            for candidate in smoke.CpuCandidate:
                with smoke.local_cpu_backend(Path("backend.tar.gz"), Path("public.gguf"),
                                             candidate=candidate) as selected:
                    self.assertEqual(selected.manifest["qualification"], "candidate")
                    self.assertTrue(selected.manifest["id"].startswith(candidate.value.split("-q4-")[0]))
                    verify.assert_called_with(Path("public.gguf"), selected.manifest["size_bytes"],
                                              selected.manifest["sha256"])

            run.return_value.stdout = smoke.PROMPT + " banana"
            with self.assertRaisesRegex(ValueError, "expected the first answer"):
                smoke.smoke(Path("backend.tar.gz"), Path("public.gguf"))
            archive.return_value.__enter__.return_value.extractall.side_effect = None
            with self.assertRaisesRegex(ValueError, "must contain one"):
                smoke.smoke(Path("backend.tar.gz"), Path("public.gguf"))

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
