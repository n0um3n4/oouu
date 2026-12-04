"""Coordinate memory admission for the current account on a local Docker engine."""

from collections.abc import Iterator
from contextlib import ExitStack, contextmanager
from dataclasses import dataclass
import os
from pathlib import Path
import re
import stat
import subprocess
from time import monotonic, sleep

from scripts.check_fixture_container import PREVIEW_LIMITS, docker_engine_digest
from scripts.preview_memory import MemoryAdmissionError, require_engine_headroom


MEMORY_LABEL = "org.oouu.preview.memory-bytes"
LOCK_ROOT = Path("/tmp")
LOCK_TIMEOUT = 60


@dataclass(frozen=True, slots=True)
class MemoryAdmission:
    lock_fd: int

    def container_args(self) -> tuple[str, str]:
        return "--label", f"{MEMORY_LABEL}={PREVIEW_LIMITS.memory_bytes}"


@contextmanager
def engine_admission_lock(engine: str) -> Iterator[int]:
    import fcntl

    uid = os.geteuid()
    folder = LOCK_ROOT / f"oouu-preview-admission-{uid}"
    folder.mkdir(mode=0o700, exist_ok=True)
    with ExitStack() as scope:
        directory_fd = os.open(folder, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
        scope.callback(os.close, directory_fd)
        directory = os.fstat(directory_fd)
        if directory.st_uid != uid or directory.st_mode & 0o077:
            raise MemoryAdmissionError("The preview admission directory must be private and owned by this account.")

        lock = os.open(f"{engine}.lock", os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW | os.O_NONBLOCK,
                       0o600, dir_fd=directory_fd)
        scope.callback(os.close, lock)
        info = os.fstat(lock)
        if not stat.S_ISREG(info.st_mode) or info.st_uid != uid or info.st_mode & 0o077:
            raise MemoryAdmissionError("The preview admission lock must be a private regular file.")

        deadline = monotonic() + LOCK_TIMEOUT
        while True:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                break
            except BlockingIOError as error:
                if monotonic() >= deadline:
                    raise MemoryAdmissionError("Timed out waiting for Docker preview memory admission.") from error
                sleep(0.05)
        yield lock


def reserved_memory_bytes(environment: dict[str, str]) -> int:
    template = '{{.Label "' + MEMORY_LABEL + '"}}'
    rows = subprocess.check_output(
        ["docker", "container", "ls", "--all", "--filter", f"label={MEMORY_LABEL}",
         "--format", template],
        timeout=5, env=environment,
    ).splitlines()
    if any(re.fullmatch(rb"[1-9][0-9]{0,18}", row) is None for row in rows):
        raise MemoryAdmissionError("Docker returned an invalid preview memory reservation.")
    return sum(int(row) for row in rows)


@contextmanager
def admit_memory(image: str, environment: dict[str, str], required_bytes: int) -> Iterator[MemoryAdmission]:
    """Hold admission until startup has recorded the new container reservations."""
    with ExitStack() as scope:
        try:
            lock_fd = scope.enter_context(engine_admission_lock(docker_engine_digest(environment)))
            reserved = reserved_memory_bytes(environment)
        except (OSError, subprocess.SubprocessError) as error:
            raise MemoryAdmissionError("Could not read Docker preview memory reservations.") from error
        require_engine_headroom(image, environment, required_bytes + reserved)
        yield MemoryAdmission(lock_fd)
