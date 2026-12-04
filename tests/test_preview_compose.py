"""Cover Compose preview prerequisites, isolation evidence and cleanup."""

import json
import os
from pathlib import Path
import subprocess
import unittest
from unittest.mock import patch

from scripts import check_preview_compose as check


class PreviewComposeTests(unittest.TestCase):
    def test_requires_a_non_root_local_engine(self) -> None:
        with patch.object(check.sys, "platform", "linux"), \
             patch.object(check.os, "geteuid", return_value=1000) as uid, \
             patch.object(check.os, "getegid", return_value=1001), \
             patch.object(check.subprocess, "check_output", return_value="unix:///test/docker.sock\n") as inspect:
            with patch.dict(os.environ, {}, clear=True):
                self.assertEqual(check.require_local_docker(), "1000:1001")
                inspect.assert_called_once()
            with patch.dict(os.environ, {"DOCKER_HOST": "ssh://example.invalid"}, clear=True):
                with self.assertRaisesRegex(SystemExit, "local Docker Unix socket"):
                    check.require_local_docker()
                uid.return_value = 0
                with self.assertRaisesRegex(SystemExit, "non-root"):
                    check.require_local_docker()

    def test_verifies_exit_status_mounts_and_isolation_settings(self) -> None:
        mounts = [("bind", "/synthetic/ipc", "/ipc", False)]
        raw_mounts = json.dumps([{"Type": "bind", "Source": "/synthetic/ipc",
                                  "Destination": "/ipc", "RW": False}])
        good = f'none true 1000:1001 ["ALL"]\n{raw_mounts}\n'
        with patch.object(check.subprocess, "check_output") as output:
            output.side_effect = [b"0\n", good]
            check.verify_service("worker", "1000:1001", mounts)
            for results, reason in (
                ([b"1\n"], "exit successfully"),
                ([b"0\n", good.replace("none", "bridge", 1)], "isolation settings"),
                ([b"0\n", good.replace("false", "true", 1)], "unexpected directory"),
            ):
                with self.subTest(reason=reason), self.assertRaisesRegex(AssertionError, reason):
                    output.side_effect = results
                    check.verify_service("worker", "1000:1001", mounts)

    def test_tears_down_only_its_project_after_success_or_failure(self) -> None:
        reviewed = (check.ROOT / "quality/demo-result.json").read_bytes()
        with patch.object(check, "require_local_docker", return_value="1000:1001"), \
             patch.object(check, "build_core", return_value="sha256:core"), \
             patch.object(check, "build_image", return_value="sha256:worker"), \
             patch.object(check, "verify_service") as verify, \
             patch.object(check.subprocess, "run") as run, \
             patch.object(check.subprocess, "check_output") as output:
            output.side_effect = ["core-id\n", "worker-id\n", reviewed]
            self.assertEqual(check.qualify()["status"], "passed")
            up, down = run.call_args_list
            self.assertEqual(down.args[0][:-3], up.args[0][:-5])
            self.assertIn("--no-build", up.args[0])
            env = up.kwargs["env"]
            ipc = env["OOUU_PREVIEW_IPC"]
            artifacts = env["OOUU_PREVIEW_ARTIFACTS"]
            self.assertFalse(Path(ipc).parent.exists())
            verify.assert_any_call("core-id", "1000:1001",
                                   [("bind", ipc, "/ipc", True),
                                    ("bind", artifacts, "/artifacts", True)])
            verify.assert_any_call("worker-id", "1000:1001", [("bind", ipc, "/ipc", False)])

            output.side_effect = ["core-id\n", "worker-id\n", b"wrong"]
            with self.assertRaisesRegex(AssertionError, "did not replay"):
                check.qualify()
            self.assertEqual(run.call_args.args[0][-3:], ["down", "--timeout", "2"])

            run.side_effect = [subprocess.TimeoutExpired("docker", 30), None]
            with self.assertRaises(subprocess.TimeoutExpired):
                check.qualify()
            self.assertEqual(run.call_args.args[0][-3:], ["down", "--timeout", "2"])
