"""Serve the paired app's bounded spreadsheet requests in an offline worker."""

from contextlib import suppress
import fcntl
from pathlib import Path
import socket
import stat
import subprocess
import sys
from time import monotonic

sys.path.insert(0, str(Path(__file__).resolve().parent))
from demo import MAX_SOURCE_BYTES, read_request  # noqa: E402

HEADERS = {
    b"sales.csv.v1\n": b'{"schema_version":1,"operation":"sales.summarize"}\n',
    b"sales.xlsx.v1\n": b'{"schema_version":1,"operation":"sales.summarize_xlsx"}\n',
}
MAX_SUMMARY_BYTES = 64 * 1024


def summarize(prefix: bytes, snapshot: bytes) -> bytes:
    """Reap a fresh parser process before the next request."""
    if not 0 < len(snapshot) <= MAX_SOURCE_BYTES:
        return b"rejected\n"
    try:
        child = subprocess.run(
            [sys.executable, "-I", "-B", "/app/scripts/demo.py", "--worker"],
            input=prefix + snapshot, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
            env={}, timeout=20, check=False,
        )
    except (OSError, subprocess.TimeoutExpired):
        return b"unavailable\n"
    if child.returncode != 0:
        return b"rejected\n"
    _, newline, data = child.stdout.partition(b"\n")
    if not newline or not 0 < len(data) <= MAX_SUMMARY_BYTES:
        return b"unavailable\n"
    return b"ok\n" + data


def handle(connection: socket.socket) -> None:
    try:
        request = read_request(connection, monotonic() + 5)
        prefix = HEADERS.get(request.readline(32))
        reply = b"rejected\n" if prefix is None else summarize(prefix, request.read())
    except (OSError, SystemExit):
        reply = b"rejected\n"
    with suppress(OSError):
        connection.settimeout(5)
        connection.sendall(reply)


def serve(directory: Path) -> None:
    mode = directory.lstat().st_mode
    if not stat.S_ISDIR(mode) or mode & 0o077:
        raise SystemExit("The spreadsheet service needs a private socket directory.")
    endpoint = directory / "sales.sock"
    with (directory / "worker.lock").open("ab") as lock, socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as server:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        with suppress(FileNotFoundError):
            if not stat.S_ISSOCK(endpoint.lstat().st_mode):
                raise SystemExit("The spreadsheet socket path is already in use.")
            endpoint.unlink()
        server.bind(str(endpoint))
        endpoint.chmod(0o600)
        server.listen(1)
        while True:
            connection, _ = server.accept()
            with connection:
                handle(connection)


if __name__ == "__main__":
    serve(Path("/ipc"))
