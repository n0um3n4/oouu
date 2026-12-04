"""Verify the Linux CPU launch boundary with a synthetic completion process."""

import json
import os
from pathlib import Path
from select import select
from shlex import quote
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import monotonic, sleep
from unittest.mock import patch

from scripts.cpu_workspace import cpu_workspace
from scripts.smoke_local_model import ROOT, CpuLaunchTools, LocalCpuBackend


PROBE = """
import json
import os
import socket

print(json.dumps({
    "network_namespace": os.readlink("/proc/self/ns/net"),
    "network_interfaces": [name for _, name in socket.if_nameindex()],
    "uid": os.getuid(),
}))
"""

STALL = """
import os
from pathlib import Path
import time

lease = int(Path("lease-fd").read_text(encoding="utf-8"))
if not os.path.samestat(os.fstat(lease), Path.cwd().stat()):
    raise SystemExit("The completion did not inherit its workspace lease")
pid = Path("pid.pending")
pid.write_text(str(os.getpid()), encoding="utf-8")
pid.rename("completion.pid")
time.sleep(15)
"""

OWNER = """
import json
from pathlib import Path
from shutil import copy2
import sys

from scripts.cpu_workspace import cpu_workspace
from scripts.smoke_local_model import CpuLaunchTools, LocalCpuBackend

with cpu_workspace(Path(sys.argv[1])) as workspace:
    directory = workspace.path
    executable = directory / "llama-completion"
    copy2(sys.argv[2], executable)
    model = directory / "model.gguf"
    model.write_bytes(b"synthetic staged model")
    (directory / "lease-fd").write_text(str(workspace.lease_fd), encoding="utf-8")
    print(json.dumps(str(directory)), flush=True)
    backend = LocalCpuBackend(executable, workspace, model, {}, CpuLaunchTools.from_host())
    backend.complete("synthetic crash probe")
"""


def write_probe(executable: Path, code: str) -> None:
    command = f"exec {quote(sys.executable)} -c {quote(code)}"
    executable.write_text(f"#!/bin/sh\n{command}\n", encoding="utf-8")
    executable.chmod(0o700)


def check_owner_loss(root: Path, probe: Path) -> None:
    with subprocess.Popen(
        [sys.executable, "-c", OWNER, str(root), str(probe)], cwd=ROOT, stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE, text=True,
    ) as owner:
        try:
            if not select([owner.stdout], [], [], 5)[0]:
                raise SystemExit("The evaluator did not publish a staging workspace")
            published = owner.stdout.readline()
            if not published:
                raise SystemExit("The evaluator exited before staging its files")
            abandoned = Path(json.loads(published))
            pid_file = abandoned / "completion.pid"
            deadline = monotonic() + 5
            while not pid_file.exists():
                if owner.poll() is not None or monotonic() >= deadline:
                    raise SystemExit("The synthetic completion did not start")
                sleep(0.01)

            child = os.pidfd_open(int(pid_file.read_text(encoding="utf-8")))
            try:
                if select([child], [], [], 0)[0]:
                    raise SystemExit("The synthetic completion exited before its evaluator")
                owner.kill()
                owner.wait(timeout=5)
                if not select([child], [], [], 3)[0]:
                    raise SystemExit("The synthetic completion survived the evaluator's termination")
            finally:
                os.close(child)
        finally:
            if owner.poll() is None:
                owner.kill()
                owner.wait(timeout=5)

    model = abandoned / "model.gguf"
    if model.read_bytes() != b"synthetic staged model":
        raise SystemExit("The killed evaluator did not leave the staged model")
    with cpu_workspace(root):
        if abandoned.exists() or not probe.is_file():
            raise SystemExit("Recovery failed to remove only the abandoned workspace")


def main() -> None:
    with TemporaryDirectory(prefix="oouu-cpu-isolation-") as directory, cpu_workspace(Path(directory)) as workspace:
        root = Path(directory)
        executable = workspace.path / "llama-completion"
        write_probe(executable, PROBE)
        backend = LocalCpuBackend(executable, workspace, workspace.path / "unused.gguf", {}, CpuLaunchTools.from_host())
        result = json.loads(backend.complete("synthetic isolation probe"))
        if (result["network_namespace"] == os.readlink("/proc/self/ns/net")
                or result["network_interfaces"] != ["lo"] or result["uid"] != os.getuid()):
            raise SystemExit("CPU completion did not enter a private network namespace as the current user")
        print("CPU completion used a private network namespace with only loopback")

        write_probe(executable, STALL)
        with patch.object(os, "getpid", return_value=0):
            command = backend.launch_tools.command([str(executable)])
        stale = subprocess.run(command, cwd=workspace.path, capture_output=True, text=True, timeout=5, check=False)
        if (stale.returncode != 1 or stale.stderr.strip() != "CPU evaluator exited before the completion launched"
                or (workspace.path / "completion.pid").exists()):
            raise SystemExit("The launcher failed to reject a stale evaluator PID before starting the completion")
        check_owner_loss(root, executable)
        print("CPU completion required a live evaluator and exited when its evaluator was killed")
        print("The next evaluation reclaimed the staged files and preserved the active workspace")


if __name__ == "__main__":
    main()
