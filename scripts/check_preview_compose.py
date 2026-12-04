"""Build and run a two-service offline Compose preview on a local Linux engine."""

from collections.abc import Iterator
from contextlib import contextmanager
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from uuid import uuid4

from scripts.build_preview_core import build_core
from scripts.check_fixture_container import ROOT, build_image, prepared_container

CONTAINER_EXIT_TIMEOUT = 90
PROJECT_CLEANUP_TIMEOUT = 75


def require_local_docker() -> str:
    uid = os.geteuid()
    if sys.platform != "linux" or uid == 0:
        raise SystemExit("the Compose preview check requires a non-root Linux Docker user")
    host = os.environ.get("DOCKER_HOST")
    if not host or os.environ.get("DOCKER_CONTEXT"):
        host = subprocess.check_output(
            ["docker", "context", "inspect", "--format", "{{.Endpoints.docker.Host}}"],
            text=True, timeout=5,
        ).strip()
    if not host.startswith("unix:///"):
        raise SystemExit("the Compose preview check requires a local Docker Unix socket")
    return f"{uid}:{os.getegid()}"


def verify_service(container: str, user: str, mounts: list[tuple[str, str, str, bool]]) -> None:
    status = subprocess.check_output(["docker", "wait", container], timeout=CONTAINER_EXIT_TIMEOUT)
    if status.strip() != b"0":
        raise AssertionError("preview container did not exit successfully")
    config, mounted = subprocess.check_output(
        ["docker", "inspect", "--format",
         "{{.HostConfig.NetworkMode}} {{.HostConfig.ReadonlyRootfs}} {{.Config.User}}"
         " {{json .HostConfig.CapDrop}}\n{{json .Mounts}}", container],
        text=True, timeout=5,
    ).splitlines()
    if config != f'none true {user} ["ALL"]':
        raise AssertionError("preview container isolation settings differ from the offline contract")
    actual = [(item["Type"], item["Source"], item["Destination"], item["RW"])
              for item in json.loads(mounted)]
    if sorted(actual) != sorted(mounts):
        raise AssertionError("preview container mounted an unexpected directory")


def replay_preview(core_image: str, artifacts: Path, user: str) -> bytes:
    name = f"oouu-replay-check-{uuid4().hex}"
    options = [
        "--user", user, "--mount", f"type=bind,src={artifacts},dst=/artifacts",
        core_image, "replay-run", "/artifacts", "1",
    ]
    with prepared_container(name, options):
        return subprocess.check_output(["docker", "start", "--attach", name], timeout=CONTAINER_EXIT_TIMEOUT)


@contextmanager
def completed_artifacts(root: Path = ROOT) -> Iterator[Path]:
    """Keep the verified synthetic artifacts available after Compose shuts down."""
    user = require_local_docker()
    core_image = build_core(root)
    worker_image = build_image(root)
    reviewed = (root / "quality/demo-result.json").read_bytes()
    with TemporaryDirectory(prefix="oouu-compose-") as directory:
        scratch = Path(directory).resolve()
        ipc = scratch / "ipc"
        artifacts = scratch / "artifacts"
        ipc.mkdir(mode=0o700)
        artifacts.mkdir(mode=0o700)
        env = os.environ | {
            "OOUU_PREVIEW_USER": user,
            "OOUU_PREVIEW_CORE_IMAGE": core_image,
            "OOUU_PREVIEW_WORKER_IMAGE": worker_image,
            "OOUU_PREVIEW_IPC": str(ipc),
            "OOUU_PREVIEW_ARTIFACTS": str(artifacts),
        }
        compose = [
            "docker", "compose", "--env-file", "/dev/null", "--project-directory", directory,
            "--project-name", f"oouu-preview-{uuid4().hex}",
            "--file", str(root / "deploy/compose.preview.yaml"),
        ]
        try:
            subprocess.run([*compose, "create", "--no-build", "--pull", "never"],
                           env=env, timeout=120, check=True)
            subprocess.run([*compose, "start", "core"], env=env, timeout=30, check=True)
            subprocess.run([*compose, "start", "worker"], env=env, timeout=30, check=True)
            for service, mounts in (
                ("core", [("bind", str(ipc), "/ipc", True),
                          ("bind", str(artifacts), "/artifacts", True)]),
                ("worker", [("bind", str(ipc), "/ipc", False)]),
            ):
                container = subprocess.check_output(
                    [*compose, "ps", "--all", "--quiet", service], env=env, text=True, timeout=5,
                ).strip()
                verify_service(container, user, mounts)
            replay = replay_preview(core_image, artifacts, user)
            if replay != reviewed or (ipc / "job.sock").exists():
                raise AssertionError("Compose preview did not replay cleanly")
        finally:
            subprocess.run(
                [*compose, "down", "--timeout", "2"], env=env,
                timeout=PROJECT_CLEANUP_TIMEOUT, check=True,
            )
        yield artifacts


def qualify(root: Path = ROOT) -> dict[str, str]:
    with completed_artifacts(root):
        return {"status": "passed", "mode": "two-service Linux Compose fixture",
                "network": "none for both services",
                "preview": "replayed from the Rust journal in a fresh core container"}


if __name__ == "__main__":
    print(json.dumps(qualify(), indent=2))
