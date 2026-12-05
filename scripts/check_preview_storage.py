"""Exercise preview journal recovery against a bounded Linux filesystem."""

from contextlib import closing
from errno import ENOSPC
from functools import partial
from hashlib import sha256
from http.client import HTTPConnection
import json
from pathlib import Path
from select import select
from socket import AF_UNIX, SOCK_STREAM, socket
import sqlite3
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import monotonic, sleep
from urllib.parse import urlsplit


ROOT = Path(__file__).resolve().parents[1]
SIZE_BYTES = 1024 * 1024


def fill_filesystem(path: Path) -> None:
    block = bytes(4096)
    with path.open("wb", buffering=0) as padding:
        for _ in range(SIZE_BYTES // len(block) + 1):
            try:
                padding.write(block)
            except OSError as error:
                if error.errno == ENOSPC:
                    return
                raise
    raise AssertionError("The bounded test filesystem did not report ENOSPC.")


def checkpoint_wal(state: Path) -> None:
    with closing(sqlite3.connect(state / "runs.sqlite3")) as database:
        checkpoint = database.execute("PRAGMA wal_checkpoint(TRUNCATE)").fetchone()
        assert checkpoint == (0, 0, 0), checkpoint
        assert (state / "runs.sqlite3-wal").stat().st_size == 0


def qualify_state_preflight(state: Path, *, full: bool) -> None:
    existing = sorted(state.iterdir())
    result = subprocess.run(
        [sys.executable, "-m", "scripts.launch_preview", "--preflight", "--demos-only", "--state-dir", state],
        cwd=ROOT, capture_output=True, text=True, timeout=5,
    )
    if full:
        assert result.returncode == 1 and "Free space" in result.stderr, result.stderr
    else:
        assert result.returncode == 0, result.stderr
        report = json.loads(result.stdout)
        assert report["state"]["journal_mode"] == "wal" and report["loopback"] == "passed"
    assert sorted(state.iterdir()) == existing


def qualify_full_startup(state: Path) -> None:
    with TemporaryDirectory(prefix=".startup-check-", dir=state) as directory:
        result = subprocess.run(
            [ROOT / "target/debug/oouu-api", "0", directory, "--run-demos"],
            cwd=ROOT, capture_output=True, text=True, timeout=5,
        )
        assert result.returncode == 1 and not result.stdout, (result.returncode, result.stderr)
        assert "Free space on the filesystem where OOUU saves state" in result.stderr, result.stderr


def preview_request(
    origin: str, method: str, path: str, headers: dict[str, str], body: bytes | None = None,
) -> tuple[int, dict]:
    endpoint = urlsplit(origin)
    assert endpoint.hostname == "127.0.0.1" and endpoint.port is not None
    with closing(HTTPConnection("127.0.0.1", endpoint.port, timeout=5)) as client:
        client.request(method, path, body=body, headers={"Origin": origin, **headers})
        with client.getresponse() as response:
            return response.status, json.loads(response.read())


def qualify_api(state: Path, origin: str, code: str, broker: socket) -> None:
    request = partial(preview_request, origin)
    status, session = request("POST", "/api/session", {"Authorization": f"Bearer {code}"})
    assert status == 200, status
    session_headers = {"Authorization": f"Bearer {session['token']}"}
    request_headers = {**session_headers, "Idempotency-Key": "a" * 32}
    route = "/api/demos/repair-quotes/run"

    def saved_report(run: int) -> dict:
        deadline = monotonic() + 5
        while True:
            status, report = request("GET", f"/api/runs/{run}/result", session_headers)
            if status == 200:
                return report
            assert status == 409 and monotonic() < deadline, (status, report)
            sleep(0.02)

    checkpoint_wal(state)
    padding = state / "synthetic-padding"
    fill_filesystem(padding)
    qualify_state_preflight(state, full=True)
    qualify_full_startup(state)
    status, refusal = request("POST", route, request_headers)
    assert status == 507, (status, refusal)
    assert refusal == {"error": "Free space on the drive where OOUU saves runs, then try again."}
    assert request("GET", "/api/runs", session_headers) == (200, {"runs": [], "storage_exhausted": False})
    assert not list(state.glob("*.blob"))

    padding.unlink()
    qualify_state_preflight(state, full=False)
    for _ in range(2):
        assert request("POST", route, request_headers) == (202, {"id": "1"})
    report = saved_report(1)
    fixture = ROOT / "examples/demos/repair-quotes.txt"
    assert report["template"] == "repair-quotes"
    assert report["sources"] == [{"name": fixture.name, "sha256": sha256(fixture.read_bytes()).hexdigest()}]
    status, history = request("GET", "/api/runs", session_headers)
    assert status == 200
    assert [(run["id"], run["status"]) for run in history["runs"]] == [("1", "succeeded")]

    padding.write_bytes(bytes(SIZE_BYTES // 2))
    with closing(sqlite3.connect(state / "runs.sqlite3")) as database:
        # Force the final write to grow beyond the real filesystem's capacity.
        database.executescript(f"""
            CREATE TABLE padding (bytes BLOB);
            CREATE TRIGGER grow_on_finish BEFORE UPDATE OF state ON runs
            WHEN NEW.id = 2 AND NEW.state IN ('succeeded', 'failed')
            BEGIN INSERT INTO padding VALUES (zeroblob({2 * SIZE_BYTES})); END;
        """)
    assert request("POST", route, {**session_headers, "Idempotency-Key": "b" * 32}) == (202, {"id": "2"})
    deadline = monotonic() + 5
    observed_pause = False
    while True:
        status, history = request("GET", "/api/runs", session_headers)
        assert status == 200
        latest = history["runs"][0]
        assert latest["id"] == "2" and latest["status"] != "succeeded"
        if not observed_pause and history["storage_exhausted"]:
            assert latest["status"] == "running"
            assert request("GET", "/api/runs/2/result", session_headers)[0] == 409
            assert request("GET", "/api/runs/1/result", session_headers) == (200, report)
            padding.unlink()
            with closing(sqlite3.connect(state / "runs.sqlite3")) as database:
                database.execute("DROP TRIGGER grow_on_finish")
            observed_pause = True
        if observed_pause and latest["status"] == "interrupted" and not history["storage_exhausted"]:
            assert latest["retryable"] is True
            break
        assert monotonic() < deadline, latest
        sleep(0.02)
    assert request("GET", "/api/runs/2/result", session_headers)[0] == 409
    assert request("GET", "/api/runs/1/result", session_headers) == (200, report)
    retry = {**session_headers, "Idempotency-Key": "c" * 32}
    for _ in range(2):
        assert request("POST", "/api/runs/2/retry", retry) == (202, {"id": "3"})
    assert saved_report(3) == report
    status, history = request("GET", "/api/runs", session_headers)
    assert status == 200 and not history["storage_exhausted"]
    rows = [(run["id"], run["status"], run["retry_of"]) for run in history["runs"]]
    assert rows == [("3", "succeeded", "2"), ("2", "interrupted", None), ("1", "succeeded", None)]
    qualify_imports(state, origin, session_headers, broker)


def qualify_imports(state: Path, origin: str, session_headers: dict[str, str], broker: socket) -> None:
    request = partial(preview_request, origin)
    route = "/api/sales-import"
    sheet = (ROOT / "examples/sales-previous.fixture.csv").read_bytes()
    report = {"currency": "MXN", "total": "3.50", "rows": 2, "source_sha256": sha256(sheet).hexdigest(),
              "source_lines": [2, 3], "csv_contract": "synthetic-sales-csv-v1"}
    text = (
        "Sales summary\n\nTotal: MXN 3.50\nRows: 2\n"
        f"Source SHA-256: {report['source_sha256']}\n"
        "CSV lines: 2-3\nContract: synthetic-sales-csv-v1\n"
        "Order ID column: order_id\nCurrency column: currency\nSale amount column: amount\n"
    )
    expected = {
        "status": "complete", "summary": report, "report": text,
        "draft": {"state": "DRAFT", "subject": "Sales summary", "body": text},
    }
    running = (200, {"status": "running"})
    waiting_for_space = (200, {"status": "running", "storage_exhausted": True})

    def upload(key: str) -> tuple[int, dict]:
        headers = {**session_headers, "Idempotency-Key": key, "Content-Type": "application/octet-stream"}
        return request("POST", f"{route}/csv", headers, sheet)

    def send_summary() -> None:
        peer, _ = broker.accept()
        with peer, peer.makefile("rb") as stream:
            peer.settimeout(5)
            frame = b"sales.csv.v1\n" + sheet
            assert stream.read(len(frame) + 1) == frame
            peer.sendall(b"ok\n" + json.dumps(report).encode())

    def receipt(key: str) -> tuple[int, dict]:
        return request("GET", f"{route}/{key}", session_headers)

    def wait_for_summary(key: str) -> None:
        deadline = monotonic() + 5
        while (received := receipt(key)) != (200, expected):
            assert received in (running, waiting_for_space) and monotonic() < deadline, received
            sleep(0.02)

    first = "d" * 32
    assert upload(first) == (202, {"id": first})
    send_summary()
    wait_for_summary(first)

    checkpoint_wal(state)
    padding = state / "synthetic-padding"
    fill_filesystem(padding)
    retry = "e" * 32
    status, refusal = upload(retry)
    assert status == 507, (status, refusal)
    assert receipt(first) == (200, expected)
    assert receipt(retry)[0] == 404
    assert not select([broker], [], [], 0)[0], "A refused import contacted the broker."

    padding.unlink()
    assert upload(retry) == (202, {"id": retry})
    send_summary()
    wait_for_summary(retry)
    assert receipt(first)[0] == 404

    accepted = "f" * 32
    assert upload(accepted) == (202, {"id": accepted})
    checkpoint_wal(state)
    fill_filesystem(padding)
    send_summary()
    deadline = monotonic() + 5
    while (received := receipt(accepted)) != waiting_for_space:
        assert received == running and monotonic() < deadline, received
        sleep(0.02)
    with closing(sqlite3.connect(state / "runs.sqlite3")) as database:
        assert database.execute("SELECT status, summary FROM import_receipt").fetchone() == ("running", None)
    assert upload(first)[0] == 409

    padding.unlink()
    wait_for_summary(accepted)
    assert upload(accepted) == (202, {"id": accepted})
    assert not select([broker], [], [], 0)[0], "Saving the receipt called the broker again."


def qualify() -> None:
    with TemporaryDirectory(prefix="oouu-preview-full-") as directory:
        state = Path(directory)
        subprocess.run(["mount", "-t", "tmpfs", "-o", f"size={SIZE_BYTES},mode=0700,nodev,nosuid,noexec",
                        "tmpfs", state], check=True, timeout=5)
        try:
            with socket(AF_UNIX, SOCK_STREAM) as broker:
                path = state / "broker.sock"
                broker.bind(str(path))
                path.chmod(0o600)
                broker.listen(1)
                broker.settimeout(5)
                run_preview(state, path, broker)
        finally:
            subprocess.run(["umount", state], check=True, timeout=5)
    print("Full storage refused admission and paused a demo's terminal write.")
    print("The preview kept the earlier report readable and accepted one explicit retry after recovery.")
    print("A refused retained import preserved the previous receipt and admitted the same key after space was freed.")
    print("The verified import summary committed after storage recovery without a second broker connection.")


def run_preview(state: Path, path: Path, broker: socket) -> None:
    command = [ROOT / "target/debug/oouu-api", "0", state, "--run-demos", "--import-socket", path,
               "--watch-launcher", "--retain-imports"]
    with subprocess.Popen(command, stdout=subprocess.PIPE, stdin=subprocess.PIPE, text=True) as api:
        try:
            assert api.stdout is not None
            origin = api.stdout.readline().strip()
            pairing = api.stdout.readline().strip()
            prefix = "Pairing code "
            assert pairing.startswith(prefix), "The preview did not print its pairing code."
            qualify_api(state, origin, pairing.removeprefix(prefix), broker)
        finally:
            try:
                api.communicate(timeout=5)
            except subprocess.TimeoutExpired:
                api.kill()
                api.communicate()
                raise
        assert api.returncode == 0, api.returncode


if __name__ == "__main__":
    subprocess.run([
        "unshare", "--user", "--map-root-user", "--mount", "--propagation", "private", "--kill-child",
        sys.executable, "-c", "from scripts.check_preview_storage import qualify; qualify()",
    ], cwd=ROOT, check=True, timeout=30)
