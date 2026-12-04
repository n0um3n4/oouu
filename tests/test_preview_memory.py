"""Verify the bounded Docker memory probe and admission decisions."""

import subprocess
import unittest
from unittest.mock import patch

from scripts import preview_memory as check


class PreviewMemoryTests(unittest.TestCase):
    def test_probe_admits_the_boundary_and_uses_a_mount_free_process(self) -> None:
        env = {"DOCKER_HOST": "unix:///synthetic/docker.sock"}
        with patch.object(check.subprocess, "run") as run, \
             patch.object(check.subprocess, "check_output") as output:
            output.side_effect = ["33554432 33554432 1000000000 32\n", b"MemAvailable:   131072 kB\n"]
            check.require_engine_headroom("sha256:worker", env, 128 * 1024**2)
        create, cleanup = run.call_args_list
        command = create.args[0]
        self.assertIn("sha256:worker", command)
        self.assertNotIn("--mount", command)
        self.assertEqual(command[command.index("--network") + 1], "none")
        self.assertEqual(command[command.index("--memory") + 1], "32m")
        self.assertEqual(command[command.index("--log-driver") + 1], "none")
        name = command[command.index("--name") + 1]
        self.assertEqual(cleanup.args[0], ["docker", "rm", "--force", name])
        self.assertEqual(output.call_args.args[0], ["docker", "start", "--attach", name])
        for call in (create, cleanup, output.call_args):
            self.assertEqual(call.kwargs["timeout"], check.PROBE_TIMEOUT)
            self.assertEqual(call.kwargs["env"], env)

    def test_probe_refuses_low_memory_unknown_readings_and_failed_execution(self) -> None:
        env = {"DOCKER_HOST": "unix:///synthetic/docker.sock"}
        for reply, error, message in (
            (b"MemAvailable: 131071 kB\n", check.InsufficientMemory, "128 MiB"),
            (b"MemAvailable: 0 kB\n", check.InsufficientMemory, "128 MiB"),
            (b"MemAvailable: 128 MB\n", check.MemoryAdmissionError, "usable available memory"),
            (b"", check.MemoryAdmissionError, "usable available memory"),
            (subprocess.TimeoutExpired("docker", 10), check.MemoryAdmissionError, "Could not measure"),
        ):
            with self.subTest(reply=reply), patch.object(check.subprocess, "run") as run, \
                 patch.object(check.subprocess, "check_output",
                              side_effect=["33554432 33554432 1000000000 32\n", reply]):
                with self.assertRaisesRegex(error, message):
                    check.require_engine_headroom("sha256:worker", env, 128 * 1024**2)
                self.assertEqual([call.args[0][1] for call in run.call_args_list], ["create", "rm"])
