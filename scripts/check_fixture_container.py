"""Build and qualify the Linux sales fixture worker in a disposable container."""

import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
from uuid import uuid4


ROOT = Path(__file__).resolve().parents[1]
if not __package__:
    sys.path.insert(0, str(ROOT))
from scripts.sales_xlsx_fixture import archive_parts, fixture_parts  # noqa: E402
from tools.xlsx_package import WORKSHEET  # noqa: E402

WORKER_DOCKERFILE = "deploy/worker.Dockerfile"
WORKER_FILES = (
    "scripts/demo.py",
    "tools/__init__.py",
    "tools/spec_harness.py",
    "tools/sales_csv.py",
    "tools/sales_preview.py",
    "tools/sales_source.py",
    "tools/sales_table.py",
    "tools/sales_xlsx.py",
    "tools/xlsx_package.py",
    "tools/xlsx_sheet.py",
)
REQUEST = b'{"schema_version":1,"operation":"sales.preview"}\n'
RESPONSE = b'{"schema_version":1,"result":"sales.preview"}\n'
SUMMARY_REQUEST = b'{"schema_version":1,"operation":"sales.summarize"}\n'
SUMMARY_RESPONSE = b'{"schema_version":1,"result":"sales.summarize"}\n'
SUMMARY_INPUT = b"order_id,currency,amount\nfirst,MXN,0.10\nsecond,MXN,-0.01\n"
XLSX_REQUEST = b'{"schema_version":1,"operation":"sales.summarize_xlsx"}\n'
XLSX_RESPONSE = b'{"schema_version":1,"result":"sales.summarize_xlsx"}\n'
PROXY_VARIABLES = ("ALL_PROXY", "FTP_PROXY", "HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY")
NO_PROXY_ARGS = tuple(
    argument for name in PROXY_VARIABLES for spelling in (name, name.lower())
    for argument in ("--env", f"{spelling}=")
)
RUN_LIMITS = (
    "--network", "none", "--read-only", "--cap-drop", "ALL",
    "--security-opt", "no-new-privileges", "--memory", "128m",
    "--memory-swap", "128m", "--cpus", "1", "--pids-limit", "32", *NO_PROXY_ARGS,
)
PROBE = """
import errno
import os
from pathlib import Path
import socket

assert os.getuid() == 10001
assert {name for _, name in socket.if_nameindex()} == {"lo"}
status = dict(line.split(":", 1) for line in Path("/proc/self/status").read_text().splitlines())
assert status["NoNewPrivs"].strip() == "1"
assert int(status["CapEff"], 16) == 0
assert not Path("/var/run/docker.sock").exists()
assert not Path("/app/examples").exists()
try:
    Path("/tmp/oouu-isolation-probe").write_bytes(b"fixture")
except OSError as error:
    assert error.errno == errno.EROFS, error
else:
    raise AssertionError("worker root is writable")
print("fixture worker isolation verified")
"""


def build_image(
    root: Path, *, dockerfile: str = WORKER_DOCKERFILE, files: tuple[str, ...] = WORKER_FILES,
    network: str = "none", timeout: int = 240,
) -> str:
    with TemporaryDirectory(prefix="oouu-image-build-") as directory:
        context = Path(directory) / "context"
        for name in (dockerfile, *files):
            target = context / name
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(root / name, target)
        iid = Path(directory) / "image-id"
        subprocess.run(
            ["docker", "build", "--network", network, "--iidfile", str(iid),
             "--file", str(context / dockerfile), str(context)],
            stdout=subprocess.DEVNULL, timeout=timeout, check=True,
        )
        return iid.read_text(encoding="utf-8").strip()


def run_worker(image: str, input_bytes: bytes, *, probe: bool = False) -> subprocess.CompletedProcess:
    name = f"oouu-worker-check-{uuid4().hex}"
    command = ["docker", "run", "--rm", "--interactive", "--pull", "never",
               "--name", name, *RUN_LIMITS]
    if probe:
        command.extend(["--entrypoint", "python3", image, "-I", "-B", "-c", PROBE])
    else:
        command.append(image)
    try:
        return subprocess.run(command, input=input_bytes, capture_output=True, timeout=30, check=False)
    except subprocess.TimeoutExpired:
        subprocess.run(["docker", "stop", "--timeout", "0", name],
                       capture_output=True, timeout=10, check=False)
        raise


def run_socket_workflow(image: str, driver: Path, reviewed: bytes) -> None:
    uid, gid = os.geteuid(), os.getegid()
    if uid == 0:
        raise SystemExit("run the isolated workflow check as a non-root Docker user")
    name = f"oouu-slot-check-{uuid4().hex}"
    with TemporaryDirectory(prefix="oouu-slot-") as directory:
        slot = Path(directory) / "ipc"
        slot.mkdir(mode=0o700)
        artifacts = Path(directory) / "artifacts"
        artifacts.mkdir(mode=0o700)
        endpoint = slot / "job.sock"
        command = [
            "docker", "run", "--detach", "--pull", "never", "--name", name, *RUN_LIMITS,
            "--user", f"{uid}:{gid}", "--mount", f"type=bind,src={slot},dst=/ipc,readonly",
            image, "--socket", "/ipc/job.sock",
        ]
        started = False
        try:
            subprocess.run(command, capture_output=True, timeout=20, check=True)
            started = True
            mounts = json.loads(subprocess.check_output(
                ["docker", "inspect", "--format", "{{json .Mounts}}", name], timeout=5,
            ))
            observed = [(entry["Type"], entry["Source"], entry["Destination"], entry["RW"])
                        for entry in mounts]
            if observed != [("bind", str(slot.resolve()), "/ipc", False)]:
                raise AssertionError("worker slot must be the only mount and read-only")
            preview = subprocess.check_output([driver, "isolated", endpoint, artifacts], timeout=20)
            status = subprocess.check_output(["docker", "wait", name], timeout=5)
            if preview != reviewed or status.strip() != b"0" or endpoint.exists():
                raise AssertionError("isolated workflow did not finish with a verified preview")
            rows = json.loads(subprocess.check_output([driver, "history", artifacts], timeout=5))
            if (len(rows) != 1 or rows[0]["status"] != "succeeded"
                    or rows[0]["artifact_id"] != sha256(reviewed).hexdigest()):
                raise AssertionError("isolated workflow did not journal the verified preview")
            replay = subprocess.check_output(
                [driver, "replay-run", artifacts, str(rows[0]["id"])], timeout=5,
            )
            if replay != reviewed:
                raise AssertionError("isolated workflow preview could not be replayed")
        finally:
            subprocess.run(["docker", "rm", "--force", name], capture_output=True,
                           timeout=10, check=started)


def check_summary(result: subprocess.CompletedProcess, response: bytes, expected: dict) -> None:
    result.check_returncode()
    if not result.stdout.startswith(response):
        raise AssertionError("container worker returned an invalid summary frame")
    if json.loads(result.stdout[len(response):]) != expected:
        raise AssertionError("container worker returned the wrong summary")


def qualify(driver: Path, root: Path = ROOT) -> dict[str, str]:
    image = build_image(root)
    source = (root / "examples" / "sales.fixture.csv").read_bytes()
    reviewed = (root / "quality" / "demo-result.json").read_bytes()
    result = run_worker(image, REQUEST + source)
    result.check_returncode()
    if result.stdout != RESPONSE + reviewed:
        raise AssertionError("container worker output diverged from the reviewed frame")

    check_summary(run_worker(image, SUMMARY_REQUEST + SUMMARY_INPUT), SUMMARY_RESPONSE, {
        "source_sha256": sha256(SUMMARY_INPUT).hexdigest(), "source_lines": [2, 3],
        "csv_contract": "synthetic-sales-csv-v1", "rows": 2, "currency": "MXN", "total": "0.09",
    })

    parts = fixture_parts()
    workbook = archive_parts(parts.items())
    check_summary(run_worker(image, XLSX_REQUEST + workbook), XLSX_RESPONSE, {
        "source_sha256": sha256(workbook).hexdigest(), "worksheet": "Sales", "source_rows": [2, 3],
        "xlsx_contract": "synthetic-sales-xlsx-v1", "rows": 2, "currency": "MXN", "total": "0.09",
    })
    parts[WORKSHEET] = parts[WORKSHEET].replace(b"<v>0.10</v>", b"<f>1/10</f><v>0.10</v>")
    formula = run_worker(image, XLSX_REQUEST + archive_parts(parts.items()))
    if formula.returncode != 1 or formula.stdout or b"formula cells are unsupported" not in formula.stderr:
        raise AssertionError("container worker did not reject an XLSX formula cache")

    invalid = run_worker(image, source)
    if invalid.returncode != 1 or invalid.stdout or b"invalid sales worker request header" not in invalid.stderr:
        raise AssertionError("container worker did not reject an unframed request")

    probe = run_worker(image, b"", probe=True)
    probe.check_returncode()
    if probe.stdout != b"fixture worker isolation verified\n":
        raise AssertionError("container isolation probe did not complete")
    run_socket_workflow(image, driver, reviewed)
    return {"status": "passed", "worker": "synthetic sales fixture",
            "preview": "matched reviewed frame", "summary": "matched independent exact total",
            "xlsx_summary": "matched exact total and worksheet rows",
            "xlsx_formula": "rejected cached formula value",
            "unframed_input": "rejected",
            "isolation": "non-root, loopback only, read-only root, zero capabilities",
            "rust_workflow": "published and replayed through a read-only socket mount"}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("driver", type=Path, help="path to the built Rust sales fixture driver")
    print(json.dumps(qualify(parser.parse_args().driver.resolve(strict=True)), indent=2))
