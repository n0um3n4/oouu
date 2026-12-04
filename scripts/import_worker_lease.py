"""Own and recover one offline Docker import worker in a private preview state directory."""

from collections.abc import Iterator
from contextlib import contextmanager
from dataclasses import dataclass
from hashlib import sha256
from itertools import islice
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
from uuid import uuid4

from scripts.check_fixture_container import (
    CONTAINER_CLEANUP_TIMEOUT, PREVIEW_LIMITS, RUN_LIMITS, isolated_worker_slot, verify_socket_mount,
)
from scripts.check_preview_compose import LocalDocker


LABEL = "org.oouu.import-worker"
CONTAINER_ID = re.compile(rb"[0-9a-f]{64}")


class LeaseError(OSError):
    """The launcher cannot safely take ownership of its worker slot."""


@contextmanager
def private_directory(path: Path) -> Iterator[int]:
    descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_DIRECTORY)
    try:
        info = os.fstat(descriptor)
        if info.st_uid != os.geteuid() or info.st_mode & 0o077:
            raise LeaseError("The import worker state directory must be private and owned by this account.")
        yield descriptor
    finally:
        os.close(descriptor)


def only_entry(directory: Path) -> Path | None:
    entries = list(islice(directory.iterdir(), 2))
    if len(entries) > 1:
        raise LeaseError("Multiple import lease records require manual recovery.")
    return next(iter(entries), None)


def engine_digest(environment: dict[str, str]) -> str:
    try:
        identifier = subprocess.check_output(
            ["docker", "info", "--format", "{{.ID}}"], stderr=subprocess.PIPE, timeout=5, env=environment,
        ).strip()
    except (OSError, subprocess.SubprocessError) as error:
        raise LeaseError("Start the local Docker engine for this preview and try again.") from error
    if not 0 < len(identifier) <= 128:
        raise LeaseError("Docker did not return an engine identity for the import lease.")
    return sha256(identifier).hexdigest()


@dataclass(frozen=True, slots=True)
class ImportWorkerLease:
    directory: Path
    directory_fd: int
    lock_fd: int
    engine: str
    environment: dict[str, str]

    @property
    def slot(self) -> Path:
        return self.directory / self.engine

    @property
    def name(self) -> str:
        return f"oouu-import-{self.directory.name}"

    def check_engine(self) -> None:
        if engine_digest(self.environment) != self.engine:
            raise LeaseError("The Docker engine changed while the import lease was open.")

    def recover(self) -> bool:
        self.check_engine()
        record = only_entry(self.directory)
        if record is None:
            return self.reap_container()
        if record != self.slot:
            raise LeaseError("Reopen the Docker engine that owns the interrupted import worker.")
        with private_directory(record):
            self.reap_container()
            endpoint = record / "job.sock"
            try:
                mode = endpoint.lstat().st_mode
            except FileNotFoundError:
                pass
            else:
                if not stat.S_ISSOCK(mode):
                    raise LeaseError("The interrupted import slot contains an unexpected file.")
                endpoint.unlink()
            record.rmdir()
        os.fsync(self.directory_fd)
        return True

    def reap_container(self) -> bool:
        container = subprocess.check_output(
            ["docker", "container", "ls", "--all", "--no-trunc", "--filter",
             f"label={LABEL}={self.directory.name}", "--format", "{{.ID}} {{.Names}}"],
            timeout=5, env=self.environment,
        ).split()
        if not container:
            return False
        if (len(container) != 2 or not CONTAINER_ID.fullmatch(container[0])
                or container[1] != self.name.encode("ascii")):
            raise LeaseError("Docker returned an ambiguous import worker identity.")
        worker_id = container[0].decode("ascii")
        verify_socket_mount(worker_id, self.slot, self.environment)
        subprocess.run(
            ["docker", "rm", "--force", worker_id], capture_output=True,
            timeout=CONTAINER_CLEANUP_TIMEOUT, check=True, env=self.environment, pass_fds=(self.lock_fd,),
        )
        return True

    @contextmanager
    def provision(self, options: list[str]) -> Iterator[str]:
        container = subprocess.check_output(
            ["docker", "create", "--pull", "never", "--name", self.name,
             "--label", f"{LABEL}={self.directory.name}", *RUN_LIMITS, *options],
            stderr=subprocess.PIPE, timeout=120, env=self.environment, pass_fds=(self.lock_fd,),
        ).strip()
        if not CONTAINER_ID.fullmatch(container):
            raise LeaseError("Docker did not return a full import worker ID.")
        identifier = container.decode("ascii")
        PREVIEW_LIMITS.verify(identifier, self.environment)
        yield identifier

    @contextmanager
    def worker(self, image: str) -> Iterator[Path]:
        self.check_engine()
        self.slot.mkdir(mode=0o700)
        os.fsync(self.directory_fd)
        try:
            with isolated_worker_slot(image, self.slot, env=self.environment, provision=self.provision) as endpoint:
                yield endpoint
        finally:
            self.recover()


@contextmanager
def open_import_lease(state: Path, engine: LocalDocker) -> Iterator[ImportWorkerLease]:
    import fcntl

    folder = state / "import-worker"
    with private_directory(state) as parent:
        folder.mkdir(mode=0o700, exist_ok=True)
        os.fsync(parent)
    with private_directory(folder) as lock_fd:
        try:
            fcntl.flock(lock_fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError as error:
            raise LeaseError("An import launcher already owns this state directory.") from error
        scope = only_entry(folder)
        if scope is None:
            scope = folder / uuid4().hex
            scope.mkdir(mode=0o700)
            os.fsync(lock_fd)
        if not re.fullmatch(r"[0-9a-f]{32}", scope.name):
            raise LeaseError("The import worker state contains an invalid lease identity.")
        environment = engine.environment()
        with private_directory(scope) as directory_fd:
            lease = ImportWorkerLease(scope, directory_fd, lock_fd, engine_digest(environment), environment)
            try:
                recovered = lease.recover()
            except LeaseError:
                raise
            except (OSError, subprocess.SubprocessError, AssertionError) as error:
                raise LeaseError("Could not confirm removal of the previous import worker. Check Docker and retry.") from error
            if recovered:
                print("Recovered an interrupted import worker. Select the spreadsheet again to run a new import.",
                      file=sys.stderr)
            yield lease
