"""Pause an isolated synthetic import after Docker has started its worker."""

import argparse
from pathlib import Path
import subprocess
import tempfile
from time import sleep
from unittest.mock import patch

from scripts.check_preview_compose import require_local_docker
from scripts.import_worker_lease import CONTAINER_ID, open_import_lease
from scripts.launch_preview import launch
from scripts.summarize_local_sales import Format, SalesWorker


def pause_import(state: Path, checkpoint: Path) -> int:
    tempfile.tempdir = str(checkpoint.parent)

    def pause(worker: SalesWorker, _format: Format, _snapshot: bytes) -> bytes:
        lease = worker.lease
        assert lease is not None
        with lease.worker(worker.image):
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


def refuse_first_import(state: Path) -> int:
    check_output = subprocess.check_output
    first_sample = True

    def observe(args, **options):
        nonlocal first_sample
        reply = check_output(args, **options)
        if first_sample and args[:3] == ["docker", "start", "--attach"] and args[-1].startswith("oouu-headroom-"):
            first_sample = False
            return b"MemAvailable: 0 kB\n"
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
    low_memory = mode.add_parser("low-memory-once")
    low_memory.add_argument("state", type=Path)
    container = mode.add_parser("container")
    container.add_argument("identity")
    cleanup = mode.add_parser("cleanup")
    cleanup.add_argument("state", type=Path)
    args = parser.parse_args()
    if args.action == "pause":
        raise SystemExit(pause_import(args.state, args.checkpoint))
    if args.action == "low-memory-once":
        raise SystemExit(refuse_first_import(args.state))
    if args.action == "container":
        check_container(args.identity)
    else:
        with open_import_lease(args.state, require_local_docker()):
            pass
