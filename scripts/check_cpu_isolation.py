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

pid = Path("pid.pending")
pid.write_text(str(os.getpid()), encoding="utf-8")
pid.rename("completion.pid")
time.sleep(15)
"""

OWNER = """
from pathlib import Path
import sys

from scripts.smoke_local_model import CpuLaunchTools, LocalCpuBackend

root = Path(sys.argv[1])
backend = LocalCpuBackend(root / "llama-completion", root, root / "unused.gguf",
                          {}, CpuLaunchTools.from_host())
backend.complete("synthetic crash probe")
"""


def write_probe(executable: Path, code: str) -> None:
    command = f"exec {quote(sys.executable)} -c {quote(code)}"
    executable.write_text(f"#!/bin/sh\n{command}\n", encoding="utf-8")
    executable.chmod(0o700)


def check_owner_loss(root: Path) -> None:
    pid_file = root / "completion.pid"
    with subprocess.Popen([sys.executable, "-c", OWNER, str(root)], cwd=ROOT, stdin=subprocess.DEVNULL) as owner:
        try:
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


def main() -> None:
    with TemporaryDirectory(prefix="oouu-cpu-isolation-") as directory:
        root = Path(directory)
        executable = root / "llama-completion"
        write_probe(executable, PROBE)
        backend = LocalCpuBackend(executable, root, root / "unused.gguf", {}, CpuLaunchTools.from_host())
        result = json.loads(backend.complete("synthetic isolation probe"))
        if (result["network_namespace"] == os.readlink("/proc/self/ns/net")
                or result["network_interfaces"] != ["lo"] or result["uid"] != os.getuid()):
            raise SystemExit("CPU completion did not enter a private network namespace as the current user")
        print("CPU completion used a private network namespace with only loopback")

        write_probe(executable, STALL)
        with patch.object(os, "getpid", return_value=0):
            command = backend.launch_tools.command([str(executable)])
        stale = subprocess.run(command, cwd=root, capture_output=True, text=True, timeout=5, check=False)
        if (stale.returncode != 1 or stale.stderr.strip() != "CPU evaluator exited before the completion launched"
                or (root / "completion.pid").exists()):
            raise SystemExit("The launcher failed to reject a stale evaluator PID before starting the completion")
        check_owner_loss(root)
        print("CPU completion required a live evaluator and exited when its evaluator was killed")


if __name__ == "__main__":
    main()
