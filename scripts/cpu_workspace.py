"""Own and reclaim the private staging directories for Linux CPU evaluations."""

from collections.abc import Iterator
from contextlib import ExitStack, contextmanager, suppress
from dataclasses import dataclass
import os
from pathlib import Path
import re
from shutil import rmtree
from tempfile import gettempdir
from uuid import uuid4


RUN_NAME = re.compile(r"run-[0-9a-f]{32}")


@dataclass
class CpuWorkspace:
    path: Path
    _lease_fd: int | None

    @property
    def lease_fd(self) -> int:
        if self._lease_fd is None:
            raise ValueError("The CPU staging workspace is closed")
        return self._lease_fd


@contextmanager
def directory_fd(path: str | Path, *, parent_fd: int | None = None) -> Iterator[int]:
    fd = os.open(path, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=parent_fd)
    try:
        yield fd
    finally:
        os.close(fd)


def private_directory(fd: int) -> bool:
    info = os.fstat(fd)
    return info.st_uid == os.geteuid() and (info.st_mode & 0o777) == 0o700


def reclaim_workspace(parent_fd: int, name: str) -> None:
    from fcntl import LOCK_EX, LOCK_NB, flock

    # A concurrent cleanup may remove this workspace after it appears in the scan.
    with suppress(FileNotFoundError), directory_fd(name, parent_fd=parent_fd) as fd:
        if not private_directory(fd):
            return
        try:
            flock(fd, LOCK_EX | LOCK_NB)
        except BlockingIOError:
            return
        rmtree(name, dir_fd=parent_fd)


@contextmanager
def cpu_workspace(parent: Path | None = None) -> Iterator[CpuWorkspace]:
    from fcntl import LOCK_EX, LOCK_UN, flock

    if parent is None:
        # Respect an explicit TMPDIR even when it is too full for a test write.
        parent = Path(os.environ.get("TMPDIR") or gettempdir())
    root = parent.resolve() / f"oouu-cpu-staging-v1-{os.geteuid()}"
    root.mkdir(mode=0o700, exist_ok=True)
    with directory_fd(root) as root_fd, ExitStack() as lease:
        if not private_directory(root_fd):
            raise ValueError("The CPU staging directory must be private and owned by this account")

        # Serialize registration with recovery so a new workspace is never seen unlocked.
        flock(root_fd, LOCK_EX)
        try:
            with os.scandir(root_fd) as entries:
                for entry in entries:
                    if RUN_NAME.fullmatch(entry.name) and entry.is_dir(follow_symlinks=False):
                        reclaim_workspace(root_fd, entry.name)
            name = f"run-{uuid4().hex}"
            os.mkdir(name, mode=0o700, dir_fd=root_fd)
            fd = lease.enter_context(directory_fd(name, parent_fd=root_fd))
            flock(fd, LOCK_EX)
        finally:
            flock(root_fd, LOCK_UN)

        workspace = CpuWorkspace(root / name, fd)
        try:
            yield workspace
        finally:
            # Closing our descriptor leaves any backend's copy of the lease in force.
            workspace._lease_fd = None
            lease.close()
            reclaim_workspace(root_fd, name)
