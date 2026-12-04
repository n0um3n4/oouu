"""Exercise selected-file handling and the isolated summary launcher."""

from contextlib import contextmanager, nullcontext, redirect_stderr
from io import BytesIO, StringIO
import os
from pathlib import Path
import runpy
import subprocess
import sys
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from scripts import summarize_local_sales as sales
from scripts.check_preview_compose import LocalDocker
from scripts.check_fixture_container import MemoryAdmission


class LocalSalesTests(unittest.TestCase):
    def setUp(self) -> None:
        self.root = Path(self.enterContext(TemporaryDirectory()))
        self.source = self.root / "selected table.csv"
        self.fixture = b"order_id,currency,amount\nexample,MXN,-0.01\n"
        self.source.write_bytes(self.fixture)
        self.driver = self.root / "target/debug/sales_fixture"

    def test_reads_one_regular_file_with_a_byte_limit(self) -> None:
        self.assertEqual(sales.read_snapshot(self.source), self.fixture)
        with self.source.open("wb") as oversized:
            oversized.truncate(sales.MAX_SOURCE_BYTES + 1)
        for candidate in (self.source, self.root / "empty.csv"):
            if candidate != self.source:
                candidate.touch()
            with self.subTest(candidate=candidate.name), self.assertRaisesRegex(sales.SnapshotRejected, "1 MiB"):
                sales.read_snapshot(candidate)

    def test_refuses_links_nonregular_and_missing_files(self) -> None:
        linked = self.root / "linked.csv"
        linked.symlink_to(self.source)
        fifo = self.root / "input.csv"
        os.mkfifo(fifo)
        with self.assertRaisesRegex(sales.SnapshotRejected, "regular spreadsheet"):
            sales.read_snapshot(fifo)
        for candidate in (linked, self.root / "absent.csv"):
            with self.subTest(candidate=candidate.name), self.assertRaisesRegex(sales.SnapshotRejected, "readable regular"):
                sales.read_snapshot(candidate)

    def test_refuses_a_file_changed_during_the_read(self) -> None:
        before = self.source.stat()
        after = SimpleNamespace(st_size=before.st_size, st_mtime_ns=before.st_mtime_ns,
                                st_ctime_ns=before.st_ctime_ns + 1)
        with patch.object(sales.os, "fstat", side_effect=[before, after]), \
             self.assertRaisesRegex(sales.SnapshotRejected, "changed while reading"):
            sales.read_snapshot(self.source)

    def test_dispatches_selected_bytes_and_waits_for_slot_cleanup(self) -> None:
        self.driver.parent.mkdir(parents=True)
        self.driver.touch()
        engine = LocalDocker("1000:1000", "unix:///test/docker.sock")
        visited = []
        reservation = MemoryAdmission(73)
        locked = False

        @contextmanager
        def admit(_image, _env, _required):
            nonlocal locked
            locked = True
            try:
                yield reservation
            finally:
                locked = False

        @contextmanager
        def slot(image, directory, *, env, admission):
            self.assertTrue(locked)
            self.assertEqual(image, "sha256:reviewed")
            self.assertEqual(env["DOCKER_HOST"], engine.endpoint)
            self.assertEqual(admission, reservation)
            self.assertEqual(directory.stat().st_mode & 0o777, 0o700)
            visited.append(directory)
            yield directory / "job.sock"

        def verify(*_args, **_options):
            self.assertFalse(locked)
            return b"verified output"

        with patch.object(sales, "require_local_docker", return_value=engine), \
             patch.object(sales, "require_worker_host") as preflight, \
             patch.object(sales, "admit_memory", side_effect=admit) as admission, \
             patch.object(sales, "build_image", return_value="sha256:reviewed") as build, \
             patch.object(sales, "isolated_worker_slot", side_effect=slot), \
             patch.object(sales.subprocess, "check_output", side_effect=verify) as run:
            for format in sales.Format:
                self.assertEqual(sales.summarize(format, self.source, self.root), b"verified output")
                self.assertFalse(visited[-1].exists())
                run.assert_called_with(
                    [self.driver, f"summarize-{format}", "isolated", "./job.sock"],
                    cwd=visited[-1], input=self.fixture, stderr=subprocess.DEVNULL, timeout=20, env={}, pass_fds=(),
                )
            self.assertEqual(build.call_args.kwargs["env"]["DOCKER_HOST"], engine.endpoint)
            preflight.assert_called_with(build.call_args.kwargs["env"], compose=False)
            self.assertEqual(admission.call_count, 2)
            admission.assert_called_with("sha256:reviewed", build.call_args.kwargs["env"], 128 * 1024**2)
            run.side_effect = subprocess.CalledProcessError(1, [str(self.driver)])
            with self.assertRaisesRegex(sales.SnapshotRejected, "Could not verify the XLSX"):
                sales.summarize(sales.Format.XLSX, self.source, self.root)
            self.assertFalse(visited[-1].exists())

    def test_import_verifier_keeps_the_worker_lease_until_it_exits(self) -> None:
        endpoint = self.root / "job.sock"
        lease = Mock(spec=sales.ImportWorkerLease)
        lease.lock_fd = 42
        lease.worker.return_value = nullcontext(endpoint)
        worker = sales.SalesWorker(self.driver, "sha256:reviewed", {}, lease)
        admission = MemoryAdmission(73)
        with patch.object(sales, "admit_memory", return_value=nullcontext(admission)), \
             patch.object(sales.subprocess, "check_output", return_value=b"reviewed") as run:
            self.assertEqual(worker.summarize(sales.Format.CSV, self.fixture), b"reviewed")
        lease.worker.assert_called_once_with(worker.image, admission=admission)
        self.assertEqual(run.call_args.kwargs["pass_fds"], (42,))
        self.assertEqual(run.call_args.kwargs["cwd"], endpoint.parent)

    def test_memory_refusal_prevents_provisioning_and_snapshot_dispatch(self) -> None:
        lease = Mock(spec=sales.ImportWorkerLease)
        for retention in (None, lease):
            worker = sales.SalesWorker(self.driver, "sha256:reviewed", {}, retention)
            with self.subTest(retention=retention is not None), \
                 patch.object(sales, "admit_memory",
                              side_effect=sales.MemoryAdmissionError("Free memory and try again.")), \
                 patch.object(sales, "isolated_worker_slot") as slot, \
                 patch.object(sales.subprocess, "check_output") as run:
                with self.assertRaisesRegex(sales.MemoryAdmissionError, "Free memory"):
                    worker.summarize(sales.Format.CSV, self.fixture)
                slot.assert_not_called()
                run.assert_not_called()
        lease.worker.assert_not_called()

    def test_checks_assets_and_file_before_building_the_worker(self) -> None:
        with patch.object(sales, "require_local_docker") as engine, patch.object(sales, "build_image") as build:
            with self.assertRaisesRegex(SystemExit, "make sales-import"):
                sales.summarize(sales.Format.CSV, self.source, self.root)
            engine.assert_not_called()
            self.driver.parent.mkdir(parents=True)
            self.driver.touch()
            with self.assertRaises(sales.SnapshotRejected):
                sales.summarize(sales.Format.CSV, self.root / "missing", self.root)
            with patch.object(sales, "require_worker_host", side_effect=SystemExit("Worker limits unavailable")), \
                 self.assertRaisesRegex(SystemExit, "Worker limits unavailable"):
                sales.summarize(sales.Format.CSV, self.source, self.root)
            build.assert_not_called()

    def test_cli_preserves_binary_summary_and_reports_distinct_failures(self) -> None:
        output = SimpleNamespace(buffer=BytesIO())
        with patch.object(sys, "argv", [sales.__file__, "csv", str(self.source)]), \
             patch.object(sys, "stdout", output), patch.object(sales, "summarize", return_value=b"reviewed") as run:
            sales.main()
            run.assert_called_once_with(sales.Format.CSV, self.source)
            self.assertEqual(output.buffer.getvalue(), b"reviewed")
            for error, status, detail in [
                (sales.SnapshotRejected("invalid snapshot"), 2, "invalid snapshot"),
                (sales.MemoryAdmissionError("Free memory and try again."), 1, "Free memory"),
                (subprocess.TimeoutExpired("docker", 5), 1, "could not finish"),
            ]:
                run.side_effect = error
                with redirect_stderr(StringIO()) as stderr, self.assertRaises(SystemExit) as exit_status:
                    sales.main()
                self.assertEqual(exit_status.exception.code, status)
                self.assertIn(detail, stderr.getvalue())

    def test_module_help_does_not_open_a_file_or_connect_to_docker(self) -> None:
        output = StringIO()
        with patch.object(sys, "argv", [sales.__file__, "--help"]), patch.object(sys, "stdout", output), \
             self.assertRaises(SystemExit) as exit_status:
            runpy.run_path(sales.__file__, run_name="__main__")
        self.assertEqual(exit_status.exception.code, 0)
        self.assertIn("{csv,xlsx}", output.getvalue())
