"""Serve catalog-only model transfers on a private socket."""

from contextlib import suppress
import fcntl
import json
import os
from pathlib import Path
import select
import socket
import stat
import subprocess
import sys
from time import monotonic

from scripts.cpu_workspace import directory_fd, private_directory
from scripts.download_model import DownloadExit, cache_identity, free_bytes
from scripts.smoke_local_model import CpuCandidate

MAX_REQUEST = 128
REQUEST_SECONDS = 3
TRANSFER_SECONDS = 30 * 60
CANDIDATES = {candidate.value.encode(): candidate for candidate in CpuCandidate}


def request_line(peer: socket.socket) -> bytes:
    deadline = monotonic() + REQUEST_SECONDS
    line = bytearray()
    while len(line) < MAX_REQUEST and not line.endswith(b"\n"):
        peer.settimeout(max(0.01, deadline - monotonic()))
        block = peer.recv(MAX_REQUEST - len(line))
        if not block or monotonic() > deadline:
            return b""
        line.extend(block)
    return bytes(line)


def outcome(peer: socket.socket, command: list[str]) -> DownloadExit:
    with subprocess.Popen(command, env={}, stdin=subprocess.DEVNULL,
                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as child:
        deadline = monotonic() + TRANSFER_SECONDS
        while monotonic() < deadline:
            status = child.poll()
            if status is not None:
                return DownloadExit(status) if status in DownloadExit else DownloadExit.UNAVAILABLE
            # A closed socket cancels the child before another transfer can start.
            if select.select([peer], [], [], 0.1)[0]:
                child.kill()
                return DownloadExit.UNAVAILABLE
        child.kill()
        return DownloadExit.TRANSFER_FAILED


def handle(peer: socket.socket, cache: Path) -> None:
    try:
        line = request_line(peer)
        with directory_fd(cache) as descriptor:
            if not private_directory(descriptor):
                raise ValueError("invalid model storage")
            if line == b"storage\n":
                peer.sendall(json.dumps({"available_bytes": free_bytes(descriptor)}).encode())
                return
            name, separator, manifest = line.removesuffix(b"\n").partition(b" ")
            candidate = CANDIDATES.get(name)
            if not (candidate and separator and len(manifest) == 64
                    and all(c in b"0123456789abcdef" for c in manifest) and line.endswith(b"\n")):
                raise ValueError("invalid model request")
            command = [
                "/usr/bin/setpriv", "--pdeathsig", "KILL", "--",
                sys.executable, "-B", "-E", "-S", "-m", "scripts.download_model",
                candidate.value, manifest.decode("ascii"), str(cache), cache_identity(descriptor),
                str(os.getpid()),
            ]
        result = outcome(peer, command)
    except (OSError, ValueError):
        result = DownloadExit.UNAVAILABLE
    with suppress(OSError):
        peer.sendall(f"{result.value}\n".encode())


def serve(directory: Path, cache: Path) -> None:
    with directory_fd(directory) as descriptor:
        if not private_directory(descriptor):
            raise SystemExit("The model downloader requires a private socket directory.")
    endpoint = directory / "models.sock"
    with (directory / "worker.lock").open("ab") as lock, socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as server:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        with suppress(FileNotFoundError):
            if not stat.S_ISSOCK(endpoint.lstat().st_mode):
                raise SystemExit("The model downloader socket path is already in use.")
            endpoint.unlink()
        server.bind(str(endpoint))
        endpoint.chmod(0o600)
        server.listen(1)
        while True:
            peer, _ = server.accept()
            with peer:
                handle(peer, cache)


if __name__ == "__main__":
    serve(Path("/model-ipc"), Path("/models"))
