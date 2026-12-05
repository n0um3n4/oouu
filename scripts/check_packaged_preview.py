"""Exercise a fresh Compose preview with a synthetic file and persistent state."""

import argparse
import json
from pathlib import Path
import re
import subprocess
from time import monotonic, sleep
from urllib.error import URLError
from urllib.request import ProxyHandler, Request, build_opener
from uuid import uuid4

from scripts.check_fixture_container import ROOT

ORIGIN = "http://127.0.0.1:8787"
LOCAL_HTTP = build_opener(ProxyHandler({}))


def request(path: str, *, key: str, payload: bytes | None = None,
            headers: dict[str, str] | None = None) -> dict:
    message = Request(
        ORIGIN + path, data=payload,
        headers={"Authorization": f"Bearer {key}", "Origin": ORIGIN, **(headers or {})},
    )
    with LOCAL_HTTP.open(message, timeout=5) as response:
        return json.loads(response.read(128 * 1024))


def preview_pair(compose: list[str]) -> str:
    deadline = monotonic() + 30
    while monotonic() < deadline:
        logs = subprocess.check_output([*compose, "logs", "--no-log-prefix", "app"],
                                       text=True, timeout=10)
        codes = re.findall(r"^Pairing code ([a-zA-Z0-9_-]{43})$", logs, flags=re.MULTILINE)
        if codes:
            try:
                return request("/api/session", key=codes[-1], payload=b"")["token"]
            except (URLError, OSError):
                pass
        sleep(0.5)
    raise RuntimeError("The packaged browser did not start.")


def check(bundle: Path) -> None:
    compose = ["docker", "compose", "--project-directory", str(bundle),
               "--project-name", f"oouu-check-{uuid4().hex[:12]}"]
    try:
        subprocess.run([*compose, "up", "--detach", "--wait", "--wait-timeout", "60"], timeout=100, check=True)
        key = preview_pair(compose)
        create = {"action": "create", "template": False, "definition": {
            "title": "Weekly sales", "description": "", "tags": ["Weekly"],
            "source": (ROOT / "examples/oouu/sales-to-email.oouu").read_text(encoding="utf-8"),
        }}
        headers = {"Content-Type": "application/json"}
        task = request("/api/tasks", key=key, payload=json.dumps(create).encode(), headers=headers)
        result = request(f"/api/tasks/{task['id']}/run", key=key, payload=b"",
                         headers={"Idempotency-Key": uuid4().hex})
        path = f"/api/activity/{result['id']}"
        source = (ROOT / "examples/sales-previous.fixture.csv").read_bytes()
        import_id = uuid4().hex
        request("/api/sales-import/csv", key=key, payload=source, headers={
            "Content-Type": "application/octet-stream", "Idempotency-Key": import_id,
        })
        deadline = monotonic() + 20
        while monotonic() < deadline:
            imported = request("/api/sales-import/" + import_id, key=key)
            if imported["status"] == "complete":
                assert imported["summary"]["total"] == "3.50"
                break
            if imported["status"] != "running":
                raise RuntimeError("The offline spreadsheet worker rejected the sample.")
            sleep(0.25)
        else:
            raise RuntimeError("The offline spreadsheet worker took too long.")
        request(path + "/files/orders", key=key, payload=source, headers={"X-OOUU-Filename": "sample.csv"})
        deadline = monotonic() + 30
        while monotonic() < deadline:
            record = request(path, key=key)
            if record["run"]["state"] == "finished":
                assert any("MXN 3.50" in item["text"] for item in record["results"])
                break
            if record["run"]["state"] == "failed":
                raise RuntimeError("The packaged task failed.")
            sleep(0.25)
        else:
            raise RuntimeError("The packaged task took too long.")
        subprocess.run([*compose, "restart", "app"], timeout=30, check=True)
        reopened = request(path, key=preview_pair(compose))
        assert reopened == record
        print("The local Compose preview ran the synthetic task and restored its results.")
    finally:
        subprocess.run([*compose, "down", "--volumes"], timeout=45, check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bundle", type=Path)
    check(parser.parse_args().bundle)
