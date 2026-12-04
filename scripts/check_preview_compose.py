"""Build and run a two-service offline Compose preview on a local Linux engine."""

import argparse
from collections.abc import Iterator
from contextlib import ExitStack, contextmanager
from dataclasses import dataclass
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from uuid import uuid4

from scripts.build_preview_core import build_core
from scripts.check_fixture_container import (
    CONTAINER_CLEANUP_TIMEOUT,
    CONTAINER_OPERATION_TIMEOUT,
    PREVIEW_LIMITS,
    ROOT,
    build_image,
    prepared_container,
)
from scripts.preview_memory import MemoryAdmissionError
from scripts.preview_reservations import admit_memory


COMPOSE_MEMORY_BYTES = 2 * PREVIEW_LIMITS.memory_bytes


@dataclass(frozen=True, slots=True)
class LocalDocker:
    user: str
    endpoint: str

    def environment(self) -> dict[str, str]:
        env = os.environ.copy()
        env.pop("DOCKER_CONTEXT", None)
        env.pop("BUILDX_BUILDER", None)
        env["DOCKER_HOST"] = self.endpoint
        return env


def require_local_docker() -> LocalDocker:
    if sys.platform != "linux" or (uid := os.geteuid()) == 0:
        raise SystemExit("the offline preview requires a non-root Linux Docker user")
    host = os.environ.get("DOCKER_HOST")
    if not host or os.environ.get("DOCKER_CONTEXT"):
        try:
            host = subprocess.check_output(
                ["docker", "context", "inspect", "--format", "{{.Endpoints.docker.Host}}"],
                stderr=subprocess.DEVNULL, text=True, timeout=5,
            ).strip()
        except (OSError, subprocess.SubprocessError):
            raise SystemExit("Install Docker and select a local Docker context for the offline preview.") from None
    if not host.startswith("unix:///"):
        raise SystemExit("the offline preview requires a local Docker Unix socket")
    return LocalDocker(f"{uid}:{os.getegid()}", host)


def require_worker_host(env: dict[str, str], *, compose: bool) -> dict[str, str | int]:
    fields = (
        "{{.OSType}} {{.Architecture}} {{.ServerVersion}} {{.CgroupVersion}} "
        "{{.MemoryLimit}} {{.SwapLimit}} {{.CPUCfsQuota}} {{.PidsLimit}} {{.MemTotal}}"
    )
    try:
        system, arch, version, cgroups, memory, swap, cpu, pids, total = subprocess.check_output(
            ["docker", "info", "--format", fields], env=env, stderr=subprocess.DEVNULL,
            text=True, timeout=5,
        ).split()
    except (OSError, ValueError, subprocess.SubprocessError):
        raise SystemExit("Start your local Docker engine and check that your account can access it.") from None
    if system != "linux":
        raise SystemExit("Select a Docker engine that runs Linux containers.")
    limits = {"memory limits": memory, "swap limits": swap, "CPU quotas": cpu, "process limits": pids}
    missing = [name for name, supported in limits.items() if supported != "true"]
    if missing:
        raise SystemExit(f"Enable Docker support for {', '.join(missing)} before running the offline preview.")
    try:
        engine_memory = int(total)
    except ValueError:
        raise SystemExit("Docker did not report a usable memory capacity.") from None
    required_memory = COMPOSE_MEMORY_BYTES if compose else PREVIEW_LIMITS.memory_bytes
    if engine_memory < required_memory:
        raise SystemExit(
            f"The offline preview needs at least {required_memory // 1024**2} MiB "
            "of reported Docker engine memory for its container limits."
        )
    report: dict[str, str | int] = {
        "scope": "offline worker prerequisites", "status": "passed", "engine_version": version,
        "engine_os": system, "engine_architecture": arch, "cgroup_version": cgroups,
        "engine_memory_bytes": engine_memory, "required_container_memory_bytes": required_memory,
    }
    if compose:
        try:
            plugin = subprocess.check_output(
                ["docker", "compose", "version", "--short"], env=env, stderr=subprocess.DEVNULL,
                text=True, timeout=5,
            ).strip()
        except (OSError, subprocess.SubprocessError):
            plugin = ""
        if not plugin:
            raise SystemExit("Install Docker Compose to use the offline Compose preview.")
        report["compose_version"] = plugin
    return report


def verify_service(
    container: str, user: str, mounts: list[tuple[str, str, str, bool]], env: dict[str, str],
) -> None:
    status = subprocess.check_output(
        ["docker", "wait", container], timeout=CONTAINER_OPERATION_TIMEOUT, env=env,
    )
    if status.strip() != b"0":
        raise AssertionError("preview container did not exit successfully")
    config, mounted = subprocess.check_output(
        ["docker", "inspect", "--format",
         "{{.HostConfig.NetworkMode}} {{.HostConfig.ReadonlyRootfs}} {{.Config.User}}"
         " {{json .HostConfig.CapDrop}}\n{{json .Mounts}}", container],
        text=True, timeout=5, env=env,
    ).splitlines()
    if config != f'none true {user} ["ALL"]':
        raise AssertionError("preview container isolation settings differ from the offline contract")
    actual = [(item["Type"], item["Source"], item["Destination"], item["RW"])
              for item in json.loads(mounted)]
    if sorted(actual) != sorted(mounts):
        raise AssertionError("preview container mounted an unexpected directory")


def replay_preview(core_image: str, probe_image: str, artifacts: Path, user: str, env: dict[str, str]) -> bytes:
    name = f"oouu-replay-check-{uuid4().hex}"
    options = [
        "--user", user, "--mount", f"type=bind,src={artifacts},dst=/artifacts",
        core_image, "replay-run", "/artifacts", "1",
    ]
    with ExitStack() as replay:
        with admit_memory(probe_image, env, PREVIEW_LIMITS.memory_bytes) as admission:
            replay.enter_context(prepared_container(name, options, env=env, admission=admission))
        return subprocess.check_output(
            ["docker", "start", "--attach", name], timeout=CONTAINER_OPERATION_TIMEOUT, env=env,
        )


@contextmanager
def completed_artifacts(root: Path = ROOT) -> Iterator[Path]:
    """Keep the verified synthetic artifacts available after Compose shuts down."""
    engine = require_local_docker()
    docker_env = engine.environment()
    require_worker_host(docker_env, compose=True)
    core_image = build_core(root, env=docker_env)
    worker_image = build_image(root, env=docker_env)
    reviewed = (root / "quality/demo-result.json").read_bytes()
    with TemporaryDirectory(prefix="oouu-compose-") as directory:
        scratch = Path(directory).resolve()
        ipc = scratch / "ipc"
        artifacts = scratch / "artifacts"
        ipc.mkdir(mode=0o700)
        artifacts.mkdir(mode=0o700)
        env = docker_env | {
            "OOUU_PREVIEW_USER": engine.user,
            "OOUU_PREVIEW_CORE_IMAGE": core_image,
            "OOUU_PREVIEW_WORKER_IMAGE": worker_image,
            "OOUU_PREVIEW_IPC": str(ipc),
            "OOUU_PREVIEW_ARTIFACTS": str(artifacts),
            "OOUU_PREVIEW_MEMORY_BYTES": str(PREVIEW_LIMITS.memory_bytes),
        }
        compose = [
            "docker", "compose", "--env-file", "/dev/null", "--project-directory", directory,
            "--project-name", f"oouu-preview-{uuid4().hex}",
            "--file", str(root / "deploy/compose.preview.yaml"),
        ]
        mounts = {
            "core": [("bind", str(ipc), "/ipc", True),
                     ("bind", str(artifacts), "/artifacts", True)],
            "worker": [("bind", str(ipc), "/ipc", False)],
        }
        try:
            with ExitStack() as project:
                with admit_memory(worker_image, docker_env, COMPOSE_MEMORY_BYTES) as admission:
                    project.callback(subprocess.run, [*compose, "down", "--timeout", "2"],
                                     env=env, timeout=CONTAINER_CLEANUP_TIMEOUT, check=True)
                    subprocess.run([*compose, "create", "--no-build", "--pull", "never"],
                                   env=env, timeout=120, check=True, pass_fds=(admission.lock_fd,))
                    containers = {
                        service: subprocess.check_output(
                            [*compose, "ps", "--all", "--quiet", service], env=env, text=True, timeout=5,
                        ).strip() for service in mounts
                    }
                    for container in containers.values():
                        PREVIEW_LIMITS.verify(container, docker_env)
                        admission.verify(container, docker_env)
                for container in containers.values():
                    subprocess.run(["docker", "start", container], env=docker_env,
                                   stdout=subprocess.DEVNULL, timeout=30, check=True)
                for service, container in containers.items():
                    verify_service(container, engine.user, mounts[service], docker_env)
            replay = replay_preview(core_image, worker_image, artifacts, engine.user, docker_env)
        except MemoryAdmissionError as error:
            raise SystemExit(str(error)) from None
        if replay != reviewed or (ipc / "job.sock").exists():
            raise AssertionError("Compose preview did not replay cleanly")
        yield artifacts


def qualify(root: Path = ROOT) -> dict[str, str]:
    with completed_artifacts(root):
        return {"status": "passed", "mode": "two-service Linux Compose fixture",
                "network": "none for both services",
                "preview": "replayed from the Rust journal in a fresh core container"}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preflight", choices=("engine", "compose"), help="check local prerequisites")
    options = parser.parse_args()
    if options.preflight:
        report = require_worker_host(require_local_docker().environment(), compose=options.preflight == "compose")
    else:
        report = qualify()
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
