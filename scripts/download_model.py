"""Store a verified catalog artifact in the user's private model directory."""

import argparse
from collections.abc import Iterator
from contextlib import contextmanager, suppress
from dataclasses import dataclass
from enum import IntEnum
from errno import EDQUOT, ENOSPC
from hashlib import sha256
from http.client import HTTPException
import json
import os
from pathlib import Path
import stat
from typing import BinaryIO
from urllib.error import URLError

from scripts.cpu_workspace import directory_fd, private_directory
from scripts.model_transfer import CHUNK_BYTES, TransferError, transfer_model
from scripts.smoke_local_model import CATALOG, CpuCandidate

MAX_MANIFEST_BYTES = 8 * 1024


class DownloadExit(IntEnum):
    VERIFIED = 0
    TRANSFER_FAILED = 10
    INTEGRITY_FAILED = 11
    STORAGE_FULL = 12
    BUSY = 13
    UNAVAILABLE = 14


class DownloadError(Exception):
    def __init__(self, outcome: DownloadExit) -> None:
        super().__init__(outcome.name)
        self.outcome = outcome


@dataclass(frozen=True)
class Artifact:
    url: str
    size_bytes: int
    sha256: str

    @property
    def filename(self) -> str:
        return f"{self.sha256}.gguf"


@contextmanager
def private_file(directory: int, name: str, *, writable: bool = False) -> Iterator[BinaryIO]:
    access = (os.O_RDWR | os.O_CREAT) if writable else os.O_RDONLY
    flags = access | os.O_NOFOLLOW | os.O_NONBLOCK
    descriptor = os.open(name, flags, 0o600, dir_fd=directory)
    with os.fdopen(descriptor, "r+b" if writable else "rb", buffering=0) as source:
        info = os.fstat(descriptor)
        if (not stat.S_ISREG(info.st_mode) or info.st_uid != os.geteuid()
                or info.st_mode & 0o077 or info.st_nlink != 1):
            raise DownloadError(DownloadExit.UNAVAILABLE)
        yield source


def matches_pin(source: BinaryIO, artifact: Artifact) -> bool:
    source.seek(0)
    digest = sha256()
    remaining = artifact.size_bytes
    while remaining:
        block = source.read(min(CHUNK_BYTES, remaining))
        if not block:
            return False
        digest.update(block)
        remaining -= len(block)
    return not source.read(1) and digest.hexdigest() == artifact.sha256


def cache_identity(descriptor: int) -> str:
    info = os.fstat(descriptor)
    return f"{info.st_dev}:{info.st_ino}"


def free_bytes(directory: int) -> int:
    space = os.fstatvfs(directory)
    return space.f_bavail * space.f_frsize


def install(cache: Path, identity: str, artifact: Artifact) -> None:
    from fcntl import LOCK_EX, LOCK_NB, flock

    with directory_fd(cache) as directory:
        if not private_directory(directory) or cache_identity(directory) != identity:
            raise DownloadError(DownloadExit.UNAVAILABLE)
        try:
            flock(directory, LOCK_EX | LOCK_NB)
        except BlockingIOError:
            raise DownloadError(DownloadExit.BUSY) from None

        with suppress(FileNotFoundError), private_file(directory, artifact.filename) as installed:
            if matches_pin(installed, artifact):
                return

        partial = artifact.filename + ".part"
        try:
            with private_file(directory, partial, writable=True) as stage:
                received = os.fstat(stage.fileno()).st_size
                if received > artifact.size_bytes:
                    raise DownloadError(DownloadExit.INTEGRITY_FAILED)
                remaining = artifact.size_bytes - received
                if remaining > free_bytes(directory):
                    raise DownloadError(DownloadExit.STORAGE_FULL)
                if remaining:
                    transfer_model(artifact.url, stage, received, artifact.size_bytes)
                if not matches_pin(stage, artifact):
                    raise DownloadError(DownloadExit.INTEGRITY_FAILED)
                os.fsync(stage.fileno())
        except DownloadError as error:
            if error.outcome is DownloadExit.INTEGRITY_FAILED:
                os.unlink(partial, dir_fd=directory)
            raise
        os.replace(partial, artifact.filename, src_dir_fd=directory, dst_dir_fd=directory)
        os.fsync(directory)


def main() -> DownloadExit:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=CpuCandidate, choices=list(CpuCandidate))
    parser.add_argument("manifest_digest")
    parser.add_argument("cache", type=Path)
    parser.add_argument("cache_identity")
    parser.add_argument("parent_pid", type=int)
    args = parser.parse_args()
    if os.getppid() != args.parent_pid:
        return DownloadExit.UNAVAILABLE

    try:
        with (CATALOG / f"{args.candidate.value}.json").open("rb") as source:
            pinned = source.read(MAX_MANIFEST_BYTES + 1)
        if len(pinned) > MAX_MANIFEST_BYTES or sha256(pinned).hexdigest() != args.manifest_digest:
            return DownloadExit.UNAVAILABLE
        manifest = json.loads(pinned)
        artifact = Artifact(manifest["url"], manifest["size_bytes"], manifest["sha256"])
        install(args.cache, args.cache_identity, artifact)
    except DownloadError as error:
        return error.outcome
    except (TransferError, URLError, HTTPException, TimeoutError):
        return DownloadExit.TRANSFER_FAILED
    except OSError as error:
        return DownloadExit.STORAGE_FULL if error.errno in (ENOSPC, EDQUOT) else DownloadExit.UNAVAILABLE
    return DownloadExit.VERIFIED


if __name__ == "__main__":
    raise SystemExit(main())
