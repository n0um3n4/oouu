"""Read bounded spreadsheet snapshots from one explicitly mounted folder."""

from contextlib import contextmanager, suppress
import fcntl
import hashlib
import json
import os
from pathlib import Path
import socket
import stat

MAX_FILE_BYTES = 1024 * 1024
MAX_FILES = 16
MAX_ENTRIES = 256
MAX_REQUEST = 4096


def identity(info: os.stat_result) -> str:
    return f"{info.st_dev}:{info.st_ino}"


def name_is_safe(name: str) -> bool:
    return (
        bool(name) and name.isprintable() and len(name.encode("utf-8")) <= 180
        and not name.startswith(".") and "/" not in name and "\\" not in name
    )


def same_file(before: os.stat_result, after: os.stat_result) -> bool:
    return (before.st_dev, before.st_ino, before.st_size, before.st_mtime_ns, before.st_ctime_ns) == (
        after.st_dev, after.st_ino, after.st_size, after.st_mtime_ns, after.st_ctime_ns
    )


def snapshot(folder: int, name: str) -> bytes | None:
    if not name_is_safe(name):
        return None
    try:
        with os.fdopen(os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC,
                              dir_fd=folder), "rb") as source:
            before = os.fstat(source.fileno())
            if (not stat.S_ISREG(before.st_mode) or before.st_nlink != 1 or before.st_dev != os.fstat(folder).st_dev
                    or not 0 < before.st_size <= MAX_FILE_BYTES):
                return None
            data = source.read(MAX_FILE_BYTES + 1)
            after = os.fstat(source.fileno())
            selected = os.stat(name, dir_fd=folder, follow_symlinks=False)
            if len(data) == before.st_size and same_file(before, after) and same_file(after, selected):
                return data
    except OSError:
        return None
    return None


def candidates(folder: int, prefix: str, suffix: str) -> list[dict[str, str]]:
    selected = []
    with os.scandir(folder) as entries:
        for index, entry in enumerate(entries):
            if index >= MAX_ENTRIES:
                raise ValueError("Keep fewer files in the watched folder.")
            name = entry.name
            if not name_is_safe(name) or not name.startswith(prefix) or not name.lower().endswith(suffix):
                continue
            if len(selected) >= MAX_FILES:
                raise ValueError("Use a more specific file name for this task.")
            data = snapshot(folder, name)
            if data:
                selected.append({"name": name, "digest": hashlib.sha256(data).hexdigest()})
    return sorted(selected, key=lambda item: item["name"])


@contextmanager
def directory(path: Path):
    descriptor = os.open(path, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        yield descriptor
    finally:
        os.close(descriptor)


def reply(request: dict, folder: int) -> bytes:
    current = identity(os.fstat(folder))
    if request.get("action") == "identity":
        return json.dumps({"identity": current}).encode("ascii")
    if request.get("identity") != current:
        raise ValueError("Reconnect the watched folder.")
    prefix = request.get("prefix")
    suffix = request.get("suffix")
    if not isinstance(prefix, str) or not name_is_safe(prefix) or suffix not in (".csv", ".xlsx"):
        raise ValueError("Check the file name and type for this task.")
    if request.get("action") == "list":
        return json.dumps({"files": candidates(folder, prefix, suffix)}).encode("ascii")
    if request.get("action") == "read":
        name = request.get("name")
        digest = request.get("digest")
        if isinstance(name, str) and name.startswith(prefix) and name.lower().endswith(suffix):
            data = snapshot(folder, name)
            if data and hashlib.sha256(data).hexdigest() == digest:
                return b"ok\n" + data
        raise ValueError("The file changed. Wait for the folder to be checked again.")
    raise ValueError("Could not check the watched folder.")


def handle(connection: socket.socket, folder: int) -> None:
    try:
        connection.settimeout(3)
        with connection.makefile("rb") as source:
            encoded = source.read(MAX_REQUEST + 1)
        if len(encoded) > MAX_REQUEST:
            raise ValueError("The folder request is too large.")
        request = json.loads(encoded)
        if not isinstance(request, dict):
            raise ValueError("Could not check the watched folder.")
        data = reply(request, folder)
    except (OSError, ValueError, TypeError):
        data = b'{"error":"Could not read the watched folder. Check its files and access."}'
    with suppress(OSError):
        connection.sendall(data)


def serve(path: Path, ipc: Path) -> None:
    endpoint = ipc / "folder.sock"
    with directory(path) as folder, (ipc / "folder.lock").open("ab") as lock, \
            socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as server:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        with suppress(FileNotFoundError):
            if not stat.S_ISSOCK(endpoint.lstat().st_mode):
                raise SystemExit("The folder socket path is already in use.")
            endpoint.unlink()
        server.bind(str(endpoint))
        endpoint.chmod(0o600)
        server.listen(1)
        while True:
            connection, _ = server.accept()
            with connection:
                handle(connection, folder)


if __name__ == "__main__":
    serve(Path("/input"), Path("/folder-ipc"))
