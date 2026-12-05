"""Build and qualify the Linux sales fixture worker in a disposable container."""

import argparse
from collections.abc import Callable, Iterator
from contextlib import AbstractContextManager, contextmanager
import csv
from dataclasses import dataclass, replace
from hashlib import sha256
import json
from io import StringIO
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
from scripts.sales_xlsx_fixture import fixture_workbook  # noqa: E402

WORKER_DOCKERFILE = "deploy/worker.Dockerfile"
CONTAINER_OPERATION_TIMEOUT = 90
CONTAINER_CLEANUP_TIMEOUT = 75
WORKER_FILES = (
    "scripts/demo.py",
    "tools/__init__.py",
    "tools/spec_harness.py",
    "tools/sales_csv.py",
    "tools/sales_mapping.py",
    "tools/sales-header-evidence-v1.json",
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
ISOLATION_ARGS = (
    "--network", "none", "--read-only", "--cap-drop", "ALL",
    "--security-opt", "no-new-privileges", *NO_PROXY_ARGS,
)


@dataclass(frozen=True, slots=True)
class ResourceLimits:
    memory_mib: int
    cpus: int
    processes: int

    @property
    def memory_bytes(self) -> int:
        return self.memory_mib * 1024**2

    def docker_args(self) -> tuple[str, ...]:
        memory = f"{self.memory_mib}m"
        return (
            "--memory", memory, "--memory-swap", memory,
            "--cpus", str(self.cpus), "--pids-limit", str(self.processes),
        )

    def verify(self, container: str, env: dict[str, str] | None) -> None:
        settings = subprocess.check_output(
            ["docker", "inspect", "--format",
             "{{.HostConfig.Memory}} {{.HostConfig.MemorySwap}} "
             "{{.HostConfig.NanoCpus}} {{.HostConfig.PidsLimit}}", container],
            text=True, timeout=5, env=env,
        )
        expected = f"{self.memory_bytes} {self.memory_bytes} {self.cpus * 10**9} {self.processes}"
        if settings.strip() != expected:
            raise AssertionError("container resource limits differ from the offline preview budget")


PREVIEW_LIMITS = ResourceLimits(memory_mib=128, cpus=1, processes=32)
RUN_LIMITS = (*ISOLATION_ARGS, *PREVIEW_LIMITS.docker_args())
MEMORY_LABEL = "org.oouu.preview.memory-bytes"


@dataclass(frozen=True, slots=True)
class MemoryAdmission:
    lock_fd: int

    def container_args(self) -> tuple[str, str]:
        return "--label", f"{MEMORY_LABEL}={PREVIEW_LIMITS.memory_bytes}"

    def verify(self, container: str, env: dict[str, str] | None) -> None:
        template = '{{index .Config.Labels "' + MEMORY_LABEL + '"}}'
        value = subprocess.check_output(
            ["docker", "inspect", "--format", template, container], text=True, timeout=5, env=env,
        )
        if value.strip() != str(PREVIEW_LIMITS.memory_bytes):
            raise AssertionError("Docker did not record the preview memory reservation.")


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


def docker_engine_digest(environment: dict[str, str]) -> str:
    """Identify the selected Docker engine across local socket aliases."""
    try:
        identifier = subprocess.check_output(
            ["docker", "info", "--format", "{{.ID}}"], stderr=subprocess.PIPE, timeout=5, env=environment,
        ).strip()
    except (OSError, subprocess.SubprocessError) as error:
        raise OSError("Start the local Docker engine for this preview and try again.") from error
    if not 0 < len(identifier) <= 128:
        raise OSError("Docker did not return a usable engine identity.")
    return sha256(identifier).hexdigest()


def build_image(
    root: Path, *, dockerfile: str = WORKER_DOCKERFILE, files: tuple[str, ...] = WORKER_FILES,
    network: str = "none", timeout: int = 240, env: dict[str, str] | None = None,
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
            stdout=subprocess.DEVNULL, timeout=timeout, check=True, env=env,
        )
        return iid.read_text(encoding="utf-8").strip()


@contextmanager
def prepared_container(
    name: str, options: list[str], *, env: dict[str, str] | None = None,
    limits: ResourceLimits = PREVIEW_LIMITS,
    create_timeout: int = 120, cleanup_timeout: int = CONTAINER_CLEANUP_TIMEOUT,
    admission: MemoryAdmission | None = None,
) -> Iterator[str]:
    labels = admission.container_args() if admission is not None else ()
    create_fds = (admission.lock_fd,) if admission is not None else ()
    prepared = False
    try:
        subprocess.run(
            ["docker", "create", "--pull", "never", "--name", name,
             *ISOLATION_ARGS, *limits.docker_args(), *labels, *options],
            capture_output=True, timeout=create_timeout, check=True, env=env, pass_fds=create_fds,
        )
        prepared = True
        limits.verify(name, env)
        if admission is not None:
            admission.verify(name, env)
        yield name
    finally:
        subprocess.run(["docker", "rm", "--force", name], capture_output=True,
                       timeout=cleanup_timeout, check=prepared, env=env)


def run_worker(image: str, input_bytes: bytes, *, probe: bool = False) -> subprocess.CompletedProcess:
    name = f"oouu-worker-check-{uuid4().hex}"
    options = ["--interactive"]
    if probe:
        options.extend(["--entrypoint", "python3", image, "-I", "-B", "-c", PROBE])
    else:
        options.append(image)
    with prepared_container(name, options):
        return subprocess.run(
            ["docker", "start", "--attach", "--interactive", name],
            input=input_bytes, capture_output=True, timeout=CONTAINER_OPERATION_TIMEOUT, check=False,
        )


def verify_memory_limit(image: str) -> str:
    """Exercise the kernel memory limit with a bounded synthetic allocation."""
    limits = replace(PREVIEW_LIMITS, memory_mib=32)
    script = f"""
import mmap

print("memory fixture started", flush=True)
with mmap.mmap(-1, {limits.memory_bytes + 1024**2}) as pages:
    for offset in range(0, len(pages), mmap.PAGESIZE):
        pages[offset] = 1
"""
    name = f"oouu-memory-check-{uuid4().hex}"
    options = ["--entrypoint", "python3", image, "-I", "-B", "-c", script]
    with prepared_container(name, options, limits=limits):
        result = subprocess.run(
            ["docker", "start", "--attach", name],
            capture_output=True, timeout=CONTAINER_OPERATION_TIMEOUT, check=False,
        )
        termination = subprocess.check_output(
            ["docker", "inspect", "--format", "{{.State.OOMKilled}} {{.State.ExitCode}}", name],
            timeout=5,
        )
        observed = result.returncode, result.stdout, termination.strip()
        if observed != (137, b"memory fixture started\n", b"true 137"):
            raise AssertionError("Docker did not record the fixture's expected memory-limit termination")
    return f"Docker recorded an OOM kill at a {limits.memory_mib} MiB memory limit"


def verify_socket_mount(container: str, slot: Path, env: dict[str, str] | None) -> None:
    mounts = json.loads(subprocess.check_output(
        ["docker", "inspect", "--format", "{{json .Mounts}}", container], timeout=5, env=env,
    ))
    observed = [(entry["Type"], entry["Source"], entry["Destination"], entry["RW"]) for entry in mounts]
    if observed != [("bind", str(slot.resolve()), "/ipc", False)]:
        raise AssertionError("worker slot must be the only mount and read-only")


@contextmanager
def isolated_worker_slot(
    image: str, slot: Path, *, env: dict[str, str] | None = None,
    provision: Callable[[list[str]], AbstractContextManager[str]] | None = None,
    admission: MemoryAdmission | None = None,
) -> Iterator[Path]:
    uid, gid = os.geteuid(), os.getegid()
    if uid == 0:
        raise SystemExit("run the isolated workflow check as a non-root Docker user")
    slot = slot.resolve()
    endpoint = slot / "job.sock"
    mount = StringIO()
    csv.writer(mount, lineterminator="\n").writerow(["type=bind", f"src={slot}", "dst=/ipc", "readonly"])
    options = [
        "--user", f"{uid}:{gid}", "--log-driver", "none",
        "--mount", mount.getvalue().removesuffix("\n"),
        image, "--socket", "/ipc/job.sock",
    ]
    container = (
        prepared_container(f"oouu-slot-check-{uuid4().hex}", options, env=env, admission=admission)
        if provision is None else provision(options)
    )
    with container as name:
        verify_socket_mount(name, slot, env)
        subprocess.run(
            ["docker", "start", name], capture_output=True,
            timeout=CONTAINER_OPERATION_TIMEOUT, check=True, env=env,
        )
        yield endpoint
        status = subprocess.check_output(
            ["docker", "wait", name], timeout=CONTAINER_OPERATION_TIMEOUT, env=env,
        )
        if status.strip() != b"0" or endpoint.exists():
            raise AssertionError("isolated worker did not finish cleanly")


def run_socket_workflow(image: str, driver: Path, reviewed: bytes) -> None:
    with TemporaryDirectory(prefix="oouu-slot-") as directory:
        slot = Path(directory) / "ipc"
        slot.mkdir(mode=0o700)
        artifacts = Path(directory) / "artifacts"
        artifacts.mkdir(mode=0o700)
        with isolated_worker_slot(image, slot) as endpoint:
            preview = subprocess.check_output([driver, "isolated", endpoint, artifacts], timeout=20)
            if preview != reviewed:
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


def run_xlsx_socket(image: str, driver: Path, workbook: bytes, expected: dict) -> None:
    with TemporaryDirectory(prefix="oouu-xlsx-slot-") as directory:
        with isolated_worker_slot(image, Path(directory)) as endpoint:
            output = subprocess.check_output(
                [driver, "summarize-xlsx", "isolated", endpoint], input=workbook, timeout=20,
            )
            if json.loads(output) != expected:
                raise AssertionError("isolated Rust XLSX summary did not match the expected evidence")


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

    workbook = fixture_workbook()
    xlsx_expected = {
        "source_sha256": sha256(workbook).hexdigest(), "worksheet": "Sales", "source_rows": [2, 3],
        "xlsx_contract": "synthetic-sales-xlsx-v1", "rows": 2, "currency": "MXN", "total": "0.09",
    }
    check_summary(run_worker(image, XLSX_REQUEST + workbook), XLSX_RESPONSE, xlsx_expected)
    formula = run_worker(image, XLSX_REQUEST + fixture_workbook(cached_formula=True))
    if formula.returncode != 1 or formula.stdout or b"formula cells are unsupported" not in formula.stderr:
        raise AssertionError("container worker did not reject an XLSX formula cache")

    invalid = run_worker(image, source)
    if invalid.returncode != 1 or invalid.stdout or b"invalid sales worker request header" not in invalid.stderr:
        raise AssertionError("container worker did not reject an unframed request")

    probe = run_worker(image, b"", probe=True)
    probe.check_returncode()
    if probe.stdout != b"fixture worker isolation verified\n":
        raise AssertionError("container isolation probe did not complete")
    memory_pressure = verify_memory_limit(image)
    run_socket_workflow(image, driver, reviewed)
    run_xlsx_socket(image, driver, workbook, xlsx_expected)
    return {"status": "passed", "worker": "synthetic sales fixture",
            "preview": "matched reviewed frame", "summary": "matched independent exact total",
            "xlsx_summary": "matched exact total and worksheet rows",
            "xlsx_formula": "rejected cached formula value",
            "rust_xlsx_summary": "matched the XLSX evidence through the read-only socket mount",
            "unframed_input": "rejected",
            "memory_pressure": memory_pressure,
            "isolation": "non-root, loopback only, read-only root, zero capabilities",
            "rust_workflow": "published and replayed through a read-only socket mount"}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("driver", type=Path, help="path to the built Rust sales fixture driver")
    print(json.dumps(qualify(parser.parse_args().driver.resolve(strict=True)), indent=2))
