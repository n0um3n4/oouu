"""Check current memory headroom in the Docker engine's Linux environment."""

from dataclasses import replace
import re
import subprocess
from uuid import uuid4

from scripts.check_fixture_container import PREVIEW_LIMITS, prepared_container


PROBE_TIMEOUT = 10
PROBE_LIMITS = replace(PREVIEW_LIMITS, memory_mib=32)
MEMORY_PROBE = """
import sys

with open("/proc/meminfo", "rb") as source:
    for line in source.read(16384).splitlines():
        if line.startswith(b"MemAvailable:"):
            sys.stdout.buffer.write(line + b"\\n")
"""


class MemoryAdmissionError(RuntimeError):
    """The launcher's memory check could not admit the workload."""


class InsufficientMemory(MemoryAdmissionError):
    """The measured headroom is below the workload's memory envelope."""


def require_engine_headroom(image: str, env: dict[str, str], required_bytes: int) -> None:
    name = f"oouu-headroom-{uuid4().hex}"
    options = ["--log-driver", "none", "--entrypoint", "python3", image, "-I", "-B", "-c", MEMORY_PROBE]
    try:
        with prepared_container(
            name, options, env=env, limits=PROBE_LIMITS,
            create_timeout=PROBE_TIMEOUT, cleanup_timeout=PROBE_TIMEOUT,
        ):
            observation = subprocess.check_output(
                ["docker", "start", "--attach", name], env=env, timeout=PROBE_TIMEOUT,
            )
    except (OSError, subprocess.SubprocessError, AssertionError) as error:
        raise MemoryAdmissionError("Could not measure available memory inside the Docker engine.") from error
    available = re.fullmatch(rb"MemAvailable:[ \t]+([0-9]{1,16})[ \t]+kB\n", observation)
    if available is None:
        raise MemoryAdmissionError("Docker's Linux environment did not report usable available memory.")
    if int(available[1]) * 1024 < required_bytes:
        raise InsufficientMemory(
            f"The Docker engine needs {required_bytes // 1024**2} MiB of available memory for this preview. "
            "Free memory and try again."
        )
