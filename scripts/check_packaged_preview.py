"""Exercise a fresh Compose preview with a synthetic file and persistent state."""

import argparse
from datetime import UTC, datetime, timedelta
from tempfile import TemporaryDirectory
import json
from pathlib import Path
import re
import subprocess
from time import monotonic, sleep
from urllib.error import URLError
from urllib.request import ProxyHandler, Request, build_opener
from uuid import uuid4

from scripts.check_fixture_container import ROOT
from scripts.check_preview_compose import require_local_docker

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


def preview_pair(compose: list[str], environment: dict[str, str]) -> str:
    deadline = monotonic() + 30
    while monotonic() < deadline:
        logs = subprocess.check_output([*compose, "logs", "--no-log-prefix", "app"],
                                       text=True, timeout=10, env=environment)
        codes = re.findall(r"^Pairing code ([a-zA-Z0-9_-]{43})$", logs, flags=re.MULTILINE)
        if codes:
            try:
                return request("/api/session", key=codes[-1], payload=b"")["token"]
            except (URLError, OSError):
                pass
        sleep(0.5)
    raise RuntimeError("The packaged browser did not start.")


def check(bundle: Path, watched: Path | None = None, *, models: bool = False, recover: bool = False) -> None:
    environment = require_local_docker().environment()
    project = f"oouu-check-{uuid4().hex[:12]}"
    compose = ["docker", "compose", "--project-directory", str(bundle),
               "--project-name", project]
    if watched is not None or models:
        compose.extend(["-f", str(bundle / "compose.yaml")])
    if watched is not None:
        compose.extend(["-f", str(bundle / "compose.folder.yaml")])
        environment["OOUU_WATCH_FOLDER"] = str(watched)
    if models:
        compose.extend(["-f", str(bundle / "compose.models.yaml")])
    try:
        subprocess.run([*compose, "up", "--detach", "--wait", "--wait-timeout", "60"], timeout=240, check=True, env=environment)
        key = preview_pair(compose, environment)
        if models:
            check_models(compose, environment, key)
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
        subprocess.run([*compose, "restart", "app"], timeout=60, check=True, env=environment)
        restored_key = preview_pair(compose, environment)
        reopened = request(path, key=restored_key)
        assert reopened == record
        if watched is not None:
            watched_task = request("/api/tasks", key=restored_key,
                payload=json.dumps(create).encode(), headers=headers)
            check_watched(watched_task, restored_key)
        if recover:
            subprocess.run([*compose, "stop"], timeout=60, check=True, env=environment)
            check_restore(bundle, environment, project, path, record)
        print("The local Compose preview ran the synthetic task and restored its results.")
    finally:
        subprocess.run([*compose, "down", "--volumes"], timeout=120, check=True, env=environment)


def check_restore(bundle: Path, environment: dict[str, str], project: str, path: str, record: dict) -> None:
    helper = ROOT / "deploy/oouu-state"
    with TemporaryDirectory(prefix="oouu-check-backup-") as directory:
        backup = Path(directory) / "backup"
        subprocess.run([helper, "backup", bundle, backup, project],
                       timeout=120, check=True, env=environment)
        result = subprocess.check_output([helper, "restore", bundle, backup],
                                         timeout=160, text=True, env=environment)
        match = re.search(r"^COMPOSE_PROJECT_NAME=(oouu-recovered-[a-z0-9]+) ", result, re.MULTILINE)
        if match is None:
            raise RuntimeError("The recovery tool did not report a fresh workspace.")
        restored = ["docker", "compose", "--project-directory", str(bundle), "--project-name", match[1]]
        try:
            subprocess.run([*restored, "up", "--detach", "--wait", "--wait-timeout", "60"],
                           timeout=120, check=True, env=environment)
            key = preview_pair(restored, environment)
            assert request(path, key=key) == record
            print("The signed bundle reopened its verified report from a backup in a fresh workspace.")
        finally:
            subprocess.run([*restored, "down", "--volumes"], timeout=120, check=True, env=environment)


def check_models(compose: list[str], environment: dict[str, str], key: str) -> None:
    setup = request("/api/setup", key=key)
    panel = setup["report"]
    assert panel["mode"] == "packaged"
    assert panel["model_storage"]["status"] == "passed"
    assert panel["model_storage"]["details"]["directory"] == "/models"
    for candidate in setup["evaluation_candidates"]:
        assert candidate["qualification"] == "candidate"
        reply = request("/api/model-downloads/" + candidate["id"], key=key)
        assert reply == {"status": "ready", "received_bytes": 0, "size_bytes": candidate["size_bytes"]}
    container = subprocess.check_output([*compose, "ps", "-q", "model-downloader"],
                                        text=True, timeout=10, env=environment).strip()
    info, = json.loads(subprocess.check_output(["docker", "inspect", container], timeout=10, env=environment))
    assert {mount["Destination"] for mount in info["Mounts"]} == {"/models", "/model-ipc"}
    assert info["HostConfig"]["ReadonlyRootfs"]
    assert not info["HostConfig"]["PortBindings"]
    print("The packaged model downloader exposed only the approved evaluation catalog.")


def check_watched(task: dict, key: str) -> None:
    def change(path: str, data: dict) -> dict:
        return request(path, key=key, payload=json.dumps(data).encode(),
                       headers={"Content-Type": "application/json"})

    change("/api/folder", {"action": "connect"})
    change("/api/folder", {"action": "watch", "task": task["id"], "revision": task["revision"],
                         "port": "orders", "prefix": "sales-"})
    due = (datetime.now(UTC) + timedelta(minutes=1)).strftime("%H:%M")
    change(f"/api/tasks/{task['id']}/schedule", {"action":"set", "revision":task["revision"],
        "rule":{"repeat":{"frequency":"daily"}, "time":due, "zone":"UTC"}})
    deadline = monotonic() + 150
    while monotonic() < deadline:
        runs = request("/api/activity", key=key)["runs"]
        run = next((record for record in runs if record["task_id"] == task["id"]), None)
        if run and run["state"] == "finished":
            result = request(f"/api/activity/{run['id']}", key=key)
            assert result["files"]["orders"] == "sales-week.csv"
            assert any("MXN 3.50" in item["text"] for item in result["results"])
            change("/api/folder", {"action":"disconnect"})
            assert not request("/api/folder", key=key)["connected"]
            print("The packaged scheduler ran from the explicitly granted watched folder.")
            return
        sleep(1)
    raise RuntimeError("The watched folder did not supply a scheduled task.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bundle", type=Path)
    parser.add_argument("--watch", action="store_true")
    parser.add_argument("--models", action="store_true")
    parser.add_argument("--recover", action="store_true")
    options = parser.parse_args()
    if options.watch:
        with TemporaryDirectory(prefix="oouu-watch-smoke-") as directory:
            watched = Path(directory)
            watched.chmod(0o755)
            (watched / "sales-week.csv").write_bytes((ROOT / "examples/sales-previous.fixture.csv").read_bytes())
            check(options.bundle, watched, models=options.models, recover=options.recover)
    else:
        check(options.bundle, models=options.models, recover=options.recover)
