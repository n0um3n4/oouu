"""Verify preview admissions across processes and reserved Docker containers."""

import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from scripts import preview_reservations as reservations


ENV = {"DOCKER_HOST": "unix:///synthetic/docker.sock"}
ENGINE = "a" * 64
BUDGET = 128 * 1024**2


class PreviewReservationTests(unittest.TestCase):
    def setUp(self) -> None:
        root = self.enterContext(TemporaryDirectory())
        self.root = Path(root)
        self.enterContext(patch.object(reservations, "LOCK_ROOT", self.root))

    def test_counts_container_labels_even_before_a_worker_starts(self) -> None:
        with patch.object(reservations.subprocess, "check_output",
                          return_value=b"134217728\n268435456\n") as output:
            self.assertEqual(reservations.reserved_memory_bytes(ENV), 3 * BUDGET)
            self.assertIn("--all", output.call_args.args[0])
            self.assertIn(f"label={reservations.MEMORY_LABEL}", output.call_args.args[0])
            self.assertEqual(output.call_args.kwargs["env"], ENV)
            output.return_value = b""
            self.assertEqual(reservations.reserved_memory_bytes(ENV), 0)
            for invalid in (b"\n", b"0\n", b"-1\n", b"unbounded\n"):
                with self.subTest(invalid=invalid), self.assertRaisesRegex(
                    reservations.MemoryAdmissionError, "invalid preview memory reservation",
                ):
                    output.return_value = invalid
                    reservations.reserved_memory_bytes(ENV)

    def test_checks_existing_and_requested_memory_under_the_same_lock(self) -> None:
        with patch.object(reservations, "docker_engine_digest", return_value=ENGINE), \
             patch.object(reservations, "reserved_memory_bytes", return_value=2 * BUDGET), \
             patch.object(reservations, "require_engine_headroom") as probe, \
             patch.object(reservations, "LOCK_TIMEOUT", 0):
            with reservations.admit_memory("sha256:worker", ENV, BUDGET) as admission:
                probe.assert_called_once_with("sha256:worker", ENV, 3 * BUDGET)
                self.assertEqual(admission.container_args(), ("--label", f"{reservations.MEMORY_LABEL}={BUDGET}"))
                with self.assertRaisesRegex(reservations.MemoryAdmissionError, "Timed out"):
                    self.enterContext(reservations.engine_admission_lock(ENGINE))
            with reservations.engine_admission_lock(ENGINE):
                pass

    def test_a_provisioning_child_keeps_the_lock_after_its_parent_closes_it(self) -> None:
        with reservations.engine_admission_lock(ENGINE) as lock:
            child = subprocess.Popen(
                [sys.executable, "-B", "-c", "import sys; sys.stdin.buffer.read()"],
                stdin=subprocess.PIPE, pass_fds=(lock,),
            )
        try:
            with patch.object(reservations, "LOCK_TIMEOUT", 0):
                with self.assertRaisesRegex(reservations.MemoryAdmissionError, "Timed out"):
                    self.enterContext(reservations.engine_admission_lock(ENGINE))
            with reservations.engine_admission_lock("b" * 64):
                pass
            with patch.object(reservations, "sleep", side_effect=lambda _: child.communicate(timeout=5)) as wait:
                with reservations.engine_admission_lock(ENGINE):
                    wait.assert_called_once()
        finally:
            if child.poll() is None:
                child.communicate(timeout=5)
        self.assertEqual(child.returncode, 0)

    def test_refuses_an_unsafe_lock_directory_or_file(self) -> None:
        folder = self.root / f"oouu-preview-admission-{os.geteuid()}"
        folder.mkdir(mode=0o700)
        folder.chmod(0o755)
        with self.assertRaisesRegex(reservations.MemoryAdmissionError, "directory must be private"):
            self.enterContext(reservations.engine_admission_lock(ENGINE))
        folder.chmod(0o700)
        lock = folder / f"{ENGINE}.lock"
        lock.mkdir()
        with self.assertRaises(OSError):
            self.enterContext(reservations.engine_admission_lock(ENGINE))
        lock.rmdir()
        lock.touch(mode=0o600)
        lock.chmod(0o644)
        with self.assertRaisesRegex(reservations.MemoryAdmissionError, "private regular file"):
            self.enterContext(reservations.engine_admission_lock(ENGINE))

    def test_fails_closed_when_the_reservation_snapshot_cannot_be_read(self) -> None:
        with patch.object(reservations, "docker_engine_digest", return_value=ENGINE), \
             patch.object(reservations, "reserved_memory_bytes",
                          side_effect=subprocess.TimeoutExpired("docker", 5)), \
             patch.object(reservations, "require_engine_headroom") as probe:
            with self.assertRaisesRegex(reservations.MemoryAdmissionError, "Could not read"):
                self.enterContext(reservations.admit_memory("sha256:worker", ENV, BUDGET))
        probe.assert_not_called()
        with reservations.engine_admission_lock(ENGINE):
            pass
