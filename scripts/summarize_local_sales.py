"""Summarize one explicitly selected local spreadsheet with an isolated worker."""

import argparse
from contextlib import ExitStack
from dataclasses import dataclass
from enum import StrEnum
import os
from pathlib import Path
import stat
import subprocess
import sys
from tempfile import TemporaryDirectory

from scripts.check_fixture_container import PREVIEW_LIMITS, ROOT, build_image, isolated_worker_slot
from scripts.check_preview_compose import LocalDocker, require_local_docker, require_worker_host
from scripts.import_worker_lease import ImportWorkerLease
from scripts.preview_memory import MemoryAdmissionError
from scripts.preview_reservations import admit_memory
from tools.sales_table import MAX_SOURCE_BYTES


class Format(StrEnum):
    CSV = "csv"
    XLSX = "xlsx"


class SnapshotRejected(ValueError):
    """The selected file could not produce a verified snapshot or summary."""


def read_snapshot(path: Path) -> bytes:
    try:
        descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        try:
            before = os.fstat(descriptor)
            if not stat.S_ISREG(before.st_mode):
                raise SnapshotRejected("Choose a regular spreadsheet file.")
            if not 0 < before.st_size <= MAX_SOURCE_BYTES:
                raise SnapshotRejected("Choose a spreadsheet between 1 byte and 1 MiB.")
            with os.fdopen(descriptor, "rb", closefd=False) as source:
                snapshot = source.read(MAX_SOURCE_BYTES + 1)
            after = os.fstat(descriptor)
            before_version = (before.st_size, before.st_mtime_ns, before.st_ctime_ns)
            after_version = (after.st_size, after.st_mtime_ns, after.st_ctime_ns)
            if before_version != after_version or len(snapshot) != before.st_size:
                raise SnapshotRejected("The selected spreadsheet changed while reading it. Select it again.")
            return snapshot
        finally:
            os.close(descriptor)
    except OSError as error:
        raise SnapshotRejected("Could not read the selected file. Choose a readable regular file.") from error


@dataclass(frozen=True, slots=True)
class SalesWorker:
    driver: Path
    image: str
    environment: dict[str, str]
    lease: ImportWorkerLease | None = None

    def summarize(self, format: Format, snapshot: bytes) -> bytes:
        with ExitStack() as scope:
            with admit_memory(self.image, self.environment, PREVIEW_LIMITS.memory_bytes) as admission:
                if self.lease is None:
                    directory = scope.enter_context(TemporaryDirectory(prefix="oouu-sales-import-"))
                    slot = isolated_worker_slot(
                        self.image, Path(directory), env=self.environment, admission=admission,
                    )
                    inherited = ()
                else:
                    slot = self.lease.worker(self.image, admission=admission)
                    inherited = (self.lease.lock_fd,)
                endpoint = scope.enter_context(slot)
            try:
                return subprocess.check_output(
                    [self.driver.absolute(), f"summarize-{format}", "isolated", f"./{endpoint.name}"],
                    cwd=endpoint.parent, input=snapshot, stderr=subprocess.DEVNULL, timeout=20, env={},
                    pass_fds=inherited,
                )
            except subprocess.CalledProcessError as error:
                raise SnapshotRejected(
                    f"Could not verify the {format.upper()} sales summary. Check the file format, "
                    "the order ID, currency and amount columns, MXN amounts, and the 1,000-row limit."
                ) from error


def sales_driver(root: Path) -> Path:
    driver = root / "target/debug/sales_fixture"
    if not driver.is_file():
        raise SystemExit("Build the sales driver with make sales-import or make browser-imports.")
    return driver


def prepare_worker(
    root: Path, driver: Path, engine: LocalDocker, *, lease: ImportWorkerLease | None = None,
) -> SalesWorker:
    env = engine.environment()
    require_worker_host(env, compose=False)
    return SalesWorker(driver, build_image(root, env=env), env, lease)


def summarize(format: Format, source: Path, root: Path = ROOT) -> bytes:
    driver = sales_driver(root)
    engine = require_local_docker()
    snapshot = read_snapshot(source)
    return prepare_worker(root, driver, engine).summarize(format, snapshot)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("format", type=Format, choices=list(Format))
    parser.add_argument("file", type=Path)
    options = parser.parse_args()
    try:
        summary = summarize(options.format, options.file)
    except SnapshotRejected as error:
        parser.exit(2, f"{error}\n")
    except MemoryAdmissionError as error:
        parser.exit(1, f"{error}\n")
    except (OSError, subprocess.SubprocessError, AssertionError):
        parser.exit(1, "The isolated sales worker could not finish. Check your local Docker engine.\n")
    sys.stdout.buffer.write(summary)


if __name__ == "__main__":
    main()
