"""Build and qualify the Linux sales fixture worker in a disposable container."""

from hashlib import sha256
import json
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
from uuid import uuid4


ROOT = Path(__file__).resolve().parents[1]
WORKER_FILES = (
    "deploy/worker.Dockerfile",
    "scripts/demo.py",
    "tools/__init__.py",
    "tools/spec_harness.py",
    "tools/sales_csv.py",
    "tools/sales_preview.py",
    "tools/sales_source.py",
)
REQUEST = b'{"schema_version":1,"operation":"sales.preview"}\n'
RESPONSE = b'{"schema_version":1,"result":"sales.preview"}\n'
SUMMARY_REQUEST = b'{"schema_version":1,"operation":"sales.summarize"}\n'
SUMMARY_RESPONSE = b'{"schema_version":1,"result":"sales.summarize"}\n'
SUMMARY_INPUT = b"order_id,currency,amount\nfirst,MXN,0.10\nsecond,MXN,-0.01\n"
RUN_LIMITS = (
    "--network", "none", "--read-only", "--cap-drop", "ALL",
    "--security-opt", "no-new-privileges", "--memory", "128m",
    "--memory-swap", "128m", "--cpus", "1", "--pids-limit", "32",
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


def build_image(root: Path) -> str:
    with TemporaryDirectory(prefix="oouu-worker-build-") as directory:
        context = Path(directory) / "context"
        for name in WORKER_FILES:
            target = context / name
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(root / name, target)
        iid = Path(directory) / "image-id"
        subprocess.run(
            ["docker", "build", "--network", "none", "--iidfile", str(iid),
             "--file", str(context / "deploy/worker.Dockerfile"), str(context)],
            stdout=subprocess.DEVNULL, timeout=240, check=True,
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


def qualify(root: Path = ROOT) -> dict[str, str]:
    image = build_image(root)
    source = (root / "examples" / "sales.fixture.csv").read_bytes()
    reviewed = (root / "quality" / "demo-result.json").read_bytes()
    result = run_worker(image, REQUEST + source)
    result.check_returncode()
    if result.stdout != RESPONSE + reviewed:
        raise AssertionError("container worker output diverged from the reviewed frame")

    summary = run_worker(image, SUMMARY_REQUEST + SUMMARY_INPUT)
    summary.check_returncode()
    if not summary.stdout.startswith(SUMMARY_RESPONSE):
        raise AssertionError("container worker returned an invalid summary frame")
    payload = json.loads(summary.stdout[len(SUMMARY_RESPONSE):])
    if payload != {
        "source_sha256": sha256(SUMMARY_INPUT).hexdigest(), "source_lines": [2, 3],
        "csv_contract": "synthetic-sales-csv-v1", "rows": 2, "currency": "MXN", "total": "0.09",
    }:
        raise AssertionError("container worker returned the wrong summary")

    invalid = run_worker(image, source)
    if invalid.returncode != 1 or invalid.stdout or b"invalid sales worker request header" not in invalid.stderr:
        raise AssertionError("container worker did not reject an unframed request")

    probe = run_worker(image, b"", probe=True)
    probe.check_returncode()
    if probe.stdout != b"fixture worker isolation verified\n":
        raise AssertionError("container isolation probe did not complete")
    return {"status": "passed", "worker": "synthetic sales fixture",
            "preview": "matched reviewed frame", "summary": "matched independent exact total",
            "unframed_input": "rejected",
            "isolation": "non-root, loopback only, read-only root, zero capabilities"}


if __name__ == "__main__":
    print(json.dumps(qualify(), indent=2))
