"""Pause an isolated synthetic import after Docker has started its worker."""

import argparse
from contextlib import ExitStack
from pathlib import Path
import subprocess
import tempfile
from time import sleep
from unittest.mock import patch

from scripts.check_preview_compose import require_local_docker
from scripts.check_fixture_container import PREVIEW_LIMITS
from scripts.import_worker_lease import CONTAINER_ID, open_import_lease
from scripts.launch_preview import launch
from scripts.preview_reservations import admit_memory
from scripts.summarize_local_sales import Format, SalesWorker


def pause_import(state: Path, checkpoint: Path) -> int:
    tempfile.tempdir = str(checkpoint.parent)

    def pause(worker: SalesWorker, _format: Format, _snapshot: bytes) -> bytes:
        lease = worker.lease
        assert lease is not None
        with ExitStack() as slot:
            with admit_memory(worker.image, worker.environment, PREVIEW_LIMITS.memory_bytes) as admission:
                slot.enter_context(lease.worker(worker.image, admission=admission))
            identity = subprocess.check_output(
                ["docker", "inspect", "--format", "{{.Id}}", lease.name],
                timeout=5, env=lease.environment,
            ).strip()
            assert CONTAINER_ID.fullmatch(identity)
            pending = checkpoint.with_suffix(".pending")
            pending.write_bytes(identity)
            pending.replace(checkpoint)
            sleep(45)
            raise TimeoutError("the crash test did not terminate the paused launcher")

    with patch.object(SalesWorker, "summarize", pause):
        return launch(demos_only=True, state_dir=state, imports=True)


def report_one_worker_of_headroom(state: Path) -> int:
    check_output = subprocess.check_output

    def observe(args, **options):
        reply = check_output(args, **options)
        if args[:3] == ["docker", "start", "--attach"] and args[-1].startswith("oouu-headroom-"):
            return f"MemAvailable: {PREVIEW_LIMITS.memory_bytes // 1024} kB\n".encode("ascii")
        return reply

    with patch.object(subprocess, "check_output", side_effect=observe):
        return launch(demos_only=True, state_dir=state, imports=True)


def check_container(identity: str) -> None:
    assert CONTAINER_ID.fullmatch(identity.encode("ascii"))
    engine = require_local_docker()
    found = subprocess.check_output(
        ["docker", "container", "ls", "--all", "--no-trunc", "--filter", f"id={identity}", "--quiet"],
        timeout=5, env=engine.environment(), text=True,
    ).strip()
    assert found in ("", identity)
    print("present" if found else "absent")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_subparsers(dest="action", required=True)
    pause = mode.add_parser("pause")
    pause.add_argument("state", type=Path)
    pause.add_argument("checkpoint", type=Path)
    headroom = mode.add_parser("one-worker-headroom")
    headroom.add_argument("state", type=Path)
    container = mode.add_parser("container")
    container.add_argument("identity")
    cleanup = mode.add_parser("cleanup")
    cleanup.add_argument("state", type=Path)
    args = parser.parse_args()
    if args.action == "pause":
        raise SystemExit(pause_import(args.state, args.checkpoint))
    if args.action == "one-worker-headroom":
        raise SystemExit(report_one_worker_of_headroom(args.state))
    if args.action == "container":
        check_container(args.identity)
    else:
        with open_import_lease(args.state, require_local_docker()):
            pass
