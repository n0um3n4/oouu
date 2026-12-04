"""Exercise a journal write refusal against a bounded Linux filesystem."""

from contextlib import closing
from errno import ENOSPC
from hashlib import sha256
from http.client import HTTPConnection
import json
from pathlib import Path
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


def qualify_api(state: Path, origin: str, code: str) -> None:
    endpoint = urlsplit(origin)
    assert endpoint.hostname == "127.0.0.1" and endpoint.port is not None

    def request(method: str, path: str, headers: dict[str, str]) -> tuple[int, dict]:
        with closing(HTTPConnection("127.0.0.1", endpoint.port, timeout=5)) as client:
            client.request(method, path, headers={"Origin": origin, **headers})
            with client.getresponse() as response:
                return response.status, json.loads(response.read())

    status, session = request("POST", "/api/session", {"Authorization": f"Bearer {code}"})
    assert status == 200, status
    session_headers = {"Authorization": f"Bearer {session['token']}"}
    request_headers = {**session_headers, "Idempotency-Key": "a" * 32}
    route = "/api/demos/repair-quotes/run"

    with closing(sqlite3.connect(state / "runs.sqlite3")) as database:
        checkpoint = database.execute("PRAGMA wal_checkpoint(TRUNCATE)").fetchone()
        assert checkpoint == (0, 0, 0), checkpoint
        assert (state / "runs.sqlite3-wal").stat().st_size == 0

    padding = state / "synthetic-padding"
    fill_filesystem(padding)
    status, refusal = request("POST", route, request_headers)
    assert status == 507, (status, refusal)
    assert refusal == {"error": "Free space on the drive where OOUU saves runs, then try again."}
    assert request("GET", "/api/runs", session_headers) == (200, {"runs": []})
    assert not list(state.glob("*.blob"))

    padding.unlink()
    for _ in range(2):
        assert request("POST", route, request_headers) == (202, {"id": "1"})
    deadline = monotonic() + 5
    while True:
        status, report = request("GET", "/api/runs/1/result", session_headers)
        if status == 200:
            break
        assert status == 409 and monotonic() < deadline, (status, report)
        sleep(0.02)
    fixture = ROOT / "examples/demos/repair-quotes.txt"
    assert report["template"] == "repair-quotes"
    assert report["sources"] == [{"name": fixture.name, "sha256": sha256(fixture.read_bytes()).hexdigest()}]
    status, history = request("GET", "/api/runs", session_headers)
    assert status == 200
    assert [(run["id"], run["status"]) for run in history["runs"]] == [("1", "succeeded")]


def qualify() -> None:
    with TemporaryDirectory(prefix="oouu-preview-full-") as directory:
        state = Path(directory)
        subprocess.run(["mount", "-t", "tmpfs", "-o", f"size={SIZE_BYTES},mode=0700,nodev,nosuid,noexec",
                        "tmpfs", state], check=True, timeout=5)
        try:
            with subprocess.Popen(
                [ROOT / "target/debug/oouu-api", "0", state, "--run-demos", "--watch-launcher"],
                stdout=subprocess.PIPE, stdin=subprocess.PIPE, text=True,
            ) as api:
                try:
                    assert api.stdout is not None
                    origin = api.stdout.readline().strip()
                    pairing = api.stdout.readline().strip()
                    prefix = "Pairing code "
                    assert pairing.startswith(prefix), "The preview did not print its pairing code."
                    qualify_api(state, origin, pairing.removeprefix(prefix))
                finally:
                    try:
                        api.communicate(timeout=5)
                    except subprocess.TimeoutExpired:
                        api.kill()
                        api.communicate()
                        raise
                assert api.returncode == 0, api.returncode
        finally:
            subprocess.run(["umount", state], check=True, timeout=5)
    print("The full journal refused the demo. The same key produced one verified report after space was freed.")


if __name__ == "__main__":
    subprocess.run([
        "unshare", "--user", "--map-root-user", "--mount", "--propagation", "private", "--kill-child",
        sys.executable, "-c", "from scripts.check_preview_storage import qualify; qualify()",
    ], cwd=ROOT, check=True, timeout=30)
