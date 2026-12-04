"""Verify the Linux CPU launch boundary with a synthetic completion process."""

import json
import os
from pathlib import Path
from shlex import quote
from shutil import which
import sys
from tempfile import TemporaryDirectory

from scripts.smoke_local_model import LocalCpuBackend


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


def main() -> None:
    launcher = which("unshare", path=os.defpath)
    if launcher is None:
        raise SystemExit("Install util-linux with unshare to check the CPU launch boundary")
    with TemporaryDirectory(prefix="oouu-cpu-isolation-") as directory:
        root = Path(directory)
        executable = root / "llama-completion"
        executable.write_text(f"#!/bin/sh\nexec {quote(sys.executable)} -c {quote(PROBE)}\n", encoding="utf-8")
        executable.chmod(0o500)
        backend = LocalCpuBackend(executable, root, root / "unused.gguf", {}, launcher)
        result = json.loads(backend.complete("synthetic isolation probe"))
    if (result["network_namespace"] == os.readlink("/proc/self/ns/net")
            or result["network_interfaces"] != ["lo"] or result["uid"] != os.getuid()):
        raise SystemExit("CPU completion did not enter a private network namespace as the current user")
    print("CPU completion used a private network namespace with only loopback")


if __name__ == "__main__":
    main()
