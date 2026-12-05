"""Serve one bounded spreadsheet import at a time from the trusted launcher."""

from contextlib import suppress
from pathlib import Path
import socket
import subprocess
from tempfile import TemporaryDirectory
from time import monotonic

from scripts.check_preview_compose import require_local_docker
from scripts.demo import read_request
from scripts.import_worker_lease import open_import_lease
from scripts.preview_memory import InsufficientMemory, MemoryAdmissionError
from scripts.summarize_local_sales import Format, SalesWorker, SnapshotRejected, prepare_worker, sales_driver
from tools.sales_table import MAX_SOURCE_BYTES


FORMATS = {b"sales.csv.v1\n": Format.CSV, b"sales.xlsx.v1\n": Format.XLSX}
MAX_SETUP_REPORT_BYTES = 8 * 1024


def process_import(connection: socket.socket, worker: SalesWorker) -> bool:
    """Return whether the broker can safely accept another worker request."""
    try:
        request = read_request(connection, monotonic() + 5)
        format = FORMATS.get(request.readline(32))
        snapshot = request.read()
        if format is None or not 0 < len(snapshot) <= MAX_SOURCE_BYTES:
            raise SnapshotRejected("invalid import request")
    except (OSError, SystemExit, SnapshotRejected):
        send_reply(connection, b"rejected\n")
        return True
    try:
        summary = worker.summarize(format, snapshot)
    except InsufficientMemory:
        send_reply(connection, b"low_memory\n")
    except SnapshotRejected:
        send_reply(connection, b"rejected\n")
    except (MemoryAdmissionError, OSError, subprocess.SubprocessError, AssertionError):
        send_reply(connection, b"unavailable\n")
        return False
    else:
        send_reply(connection, b"ok\n" + summary)
    return True


def send_reply(connection: socket.socket, reply: bytes) -> None:
    connection.settimeout(5)
    try:
        connection.sendall(reply)
    except OSError:
        # The browser service may have shut down while the worker was running.
        pass


def launch_imports(
    root: Path, command: list[str | Path], state: Path, *,
    retain: bool = False, setup_report: bytes | None = None,
) -> int:
    if setup_report is not None and len(setup_report) > MAX_SETUP_REPORT_BYTES:
        raise SystemExit("The setup report exceeds 8 KiB. Choose a shorter model directory path.")
    engine = require_local_docker()
    with open_import_lease(state, engine) as lease, \
         TemporaryDirectory(prefix="oouu-import-broker-") as directory, \
         socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as listener:
        worker = prepare_worker(root, sales_driver(root), engine, lease=lease)
        endpoint = Path(directory) / "job.sock"
        listener.bind(str(endpoint))
        endpoint.chmod(0o600)
        listener.listen(1)
        listener.settimeout(0.2)
        argv = [*command, "--import-socket", endpoint, "--watch-launcher"]
        if retain:
            argv.append("--retain-imports")
        if setup_report is not None:
            argv.append("--setup-report")
        app = subprocess.Popen(argv, cwd=root, stdin=subprocess.PIPE, pass_fds=(lease.lock_fd,))
        pipe = app.stdin
        assert pipe is not None
        try:
            if setup_report is not None:
                try:
                    pipe.write(len(setup_report).to_bytes(4, "big") + setup_report)
                    pipe.flush()
                except BrokenPipeError:
                    return app.wait()
            while app.poll() is None:
                try:
                    connection, _ = listener.accept()
                except TimeoutError:
                    continue
                with connection:
                    if not process_import(connection, worker):
                        listener.close()
                        break
            return app.wait()
        finally:
            with suppress(BrokenPipeError):
                pipe.close()
            if app.poll() is None:
                try:
                    app.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    app.kill()
                    app.wait()
