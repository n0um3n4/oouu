#!/usr/bin/env python3
"""Run one bounded CPU completion using previously downloaded public assets."""

import argparse
from collections.abc import Iterator
from contextlib import ExitStack, contextmanager, suppress
from dataclasses import dataclass
from enum import StrEnum
from errno import EDQUOT, ENOSPC
from hashlib import sha256
import json
import os
from pathlib import Path
import platform
import re
from selectors import DefaultSelector, EVENT_READ
from shutil import which
from signal import SIGKILL
import stat
import subprocess
import sys
import tarfile
from time import monotonic

ROOT = Path(__file__).resolve().parents[1]
if not __package__:
    sys.path.insert(0, str(ROOT))
from scripts.cpu_workspace import CpuWorkspace, cpu_workspace  # noqa: E402

CATALOG = ROOT / "models" / "catalog"
COMPARISONS = ROOT / "models" / "evaluation"
BACKEND = "llama.cpp b12972"
BACKEND_BYTES = 23_771_043
BACKEND_SHA256 = "8d3429e98b01976314212e41a2b710ecddccf3323692f3e6bb6e7ce6d628f639"
CONTEXT_TOKENS = 512
GENERATION_LIMIT = 24
THREADS = 2
COMPLETION_TIMEOUT_SECONDS = 40
MAX_COMPLETION_BYTES = 64 * 1024
MAX_DIAGNOSTIC_BYTES = 256 * 1024
ARTIFACT_CHUNK_BYTES = 1024 * 1024
PROMPT = (
    "Return the final word in this sequence: first apple, then banana, "
    "finally cherry. Answer:"
)
EXPECTED = "cherry"

# setpriv arms the parent-death signal before this check. Checking the owner here
# closes the window where it could have exited before the signal was armed.
EXEC_WITH_LIVE_PARENT = """
import os
import sys

if os.getppid() != int(sys.argv[1]):
    sys.exit("CPU evaluator exited before the completion launched")
os.execv(sys.argv[2], sys.argv[2:])
"""


class CpuCandidate(StrEnum):
    SMALL = "qwen2.5-0.5b-q4-k-m"
    REFERENCE = "qwen2.5-1.5b-q4-k-m"


class CpuComparison(StrEnum):
    QWEN3 = "qwen3-1.7b-q4-k-m-comparison"


type EvaluationProfile = CpuCandidate | CpuComparison
EVALUATION_PROFILES = {profile.value: profile for profile in (*CpuCandidate, *CpuComparison)}


def parse_evaluation_profile(name: str) -> EvaluationProfile:
    profile = EVALUATION_PROFILES.get(name)
    if profile is None:
        raise argparse.ArgumentTypeError(f"choose a pinned profile from {', '.join(EVALUATION_PROFILES)}")
    return profile


def read_candidate_manifest(candidate: CpuCandidate) -> dict[str, object]:
    return json.loads((CATALOG / f"{candidate.value}.json").read_text(encoding="utf-8"))


def read_evaluation_manifest(profile: EvaluationProfile) -> dict[str, object]:
    if isinstance(profile, CpuComparison):
        return json.loads((COMPARISONS / f"{profile.value}.json").read_text(encoding="utf-8"))
    return read_candidate_manifest(profile)


@dataclass(frozen=True)
class CpuLaunchTools:
    unshare: str
    setpriv: str

    @classmethod
    def from_host(cls) -> "CpuLaunchTools":
        def require_tool(name: str) -> str:
            path = which(name, path=os.defpath)
            if path is None:
                raise ValueError(f"Install util-linux with {name} to run isolated CPU inference")
            return path

        return cls(require_tool("unshare"), require_tool("setpriv"))

    def command(self, backend: list[str]) -> list[str]:
        return [
            self.unshare, "--map-current-user", "--net", "--",
            self.setpriv, "--pdeathsig", "KILL", "--",
            sys.executable, "-I", "-S", "-c", EXEC_WITH_LIVE_PARENT, str(os.getpid()),
            *backend,
        ]


def stage_artifact(path: Path, target: Path, size: int, expected: str) -> None:
    digest = sha256()
    remaining = size
    # Opening a FIFO must not block before the file type check.
    with open(
        path, "rb", buffering=0, opener=lambda name, flags: os.open(name, flags | os.O_NONBLOCK),
    ) as source:
        info = os.fstat(source.fileno())
        if not stat.S_ISREG(info.st_mode):
            raise ValueError(f"{path.name} must be a regular file")
        if info.st_size != size:
            raise ValueError(f"{path.name} does not match the pinned byte length")
        with target.open("xb") as staged:
            while remaining:
                block = source.read(min(remaining, ARTIFACT_CHUNK_BYTES))
                if not block:
                    break
                staged.write(block)
                digest.update(block)
                remaining -= len(block)
        if remaining or source.read(1):
            raise ValueError(f"{path.name} changed from the pinned byte length during verification")
    if digest.hexdigest() != expected:
        raise ValueError(f"{path.name} does not match the pinned SHA-256")
    target.chmod(0o400)


def first_answer(stdout: str) -> str:
    _before, marker, completion = stdout.partition(PROMPT)
    match = re.match(r"\s*([A-Za-z]+)\b", completion)
    if not marker or match is None:
        raise ValueError("backend did not emit a completion after the synthetic prompt")
    return match.group(1).lower()


def run_completion(
    command: list[str], *, directory: Path, environment: dict[str, str], pass_fds: tuple[int, ...] = (),
) -> str:
    deadline = monotonic() + COMPLETION_TIMEOUT_SECONDS
    output = bytearray()
    diagnostics = bytearray()
    with subprocess.Popen(
        command, cwd=directory, env=environment, start_new_session=True, pass_fds=pass_fds,
        stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, bufsize=0,
    ) as process:
        try:
            with DefaultSelector() as streams:
                streams.register(process.stdout, EVENT_READ, (output, MAX_COMPLETION_BYTES, "stdout"))
                streams.register(process.stderr, EVENT_READ, (diagnostics, MAX_DIAGNOSTIC_BYTES, "stderr"))
                while streams.get_map():
                    remaining = deadline - monotonic()
                    if remaining <= 0:
                        raise subprocess.TimeoutExpired(command, COMPLETION_TIMEOUT_SECONDS)
                    for event, _ in streams.select(remaining):
                        buffer, limit, name = event.data
                        block = os.read(event.fd, min(8192, limit - len(buffer) + 1))
                        if not block:
                            streams.unregister(event.fileobj)
                        elif len(buffer) + len(block) > limit:
                            raise ValueError(f"CPU backend exceeded the {name} limit of {limit} bytes")
                        else:
                            buffer.extend(block)
            status = process.wait(timeout=max(0, deadline - monotonic()))
        except BaseException:
            # Reap the owned child after stopping its group, including helpers holding a pipe open.
            if process.returncode is None:
                with suppress(ProcessLookupError):
                    os.killpg(process.pid, SIGKILL)
            process.wait()
            raise
    if status:
        raise subprocess.CalledProcessError(status, command)
    return output.decode("utf-8").replace("\r\n", "\n").replace("\r", "\n")


@dataclass(frozen=True)
class LocalCpuBackend:
    executable: Path
    workspace: CpuWorkspace
    model: Path
    manifest: dict[str, object]
    launch_tools: CpuLaunchTools

    def complete(self, prompt: str, *, grammar: str | None = None) -> str:
        command = [
            str(self.executable), "--offline", "-m", str(self.model.resolve()),
            "-c", str(CONTEXT_TOKENS), "-t", str(THREADS), "-ngl", "0", "--temp", "0",
            "-n", str(GENERATION_LIMIT), "--no-conversation", "-p", prompt,
        ]
        if grammar is not None:
            command.extend(["--grammar", grammar])
        directory = self.workspace.path
        try:
            return run_completion(
                self.launch_tools.command(command), directory=directory,
                environment={"HOME": str(directory), "LANG": "C", "HF_HUB_OFFLINE": "1"},
                pass_fds=(self.workspace.lease_fd,),
            )
        except subprocess.TimeoutExpired as error:
            raise ValueError(f"Isolated CPU completion exceeded its {error.timeout:g}-second time limit.") from None
        except subprocess.CalledProcessError as error:
            raise ValueError(
                f"Isolated CPU completion exited with status {error.returncode}. "
                "Check Linux user and network namespaces, setpriv and the pinned backend dependencies."
            ) from None


@contextmanager
def local_cpu_backend(
    archive: Path, model: Path, *, candidate: EvaluationProfile = CpuCandidate.SMALL,
) -> Iterator[LocalCpuBackend]:
    if (platform.system(), platform.machine()) != ("Linux", "x86_64"):
        raise ValueError("the pinned backend smoke requires Linux x86_64")
    launch_tools = CpuLaunchTools.from_host()
    manifest = read_evaluation_manifest(candidate)

    with ExitStack() as stage:
        try:
            workspace = stage.enter_context(cpu_workspace())
            sandbox = workspace.path
            backend = sandbox / "backend"
            archive_copy = sandbox / "backend.tar.gz"
            model_copy = sandbox / "model.gguf"
            stage_artifact(archive, archive_copy, BACKEND_BYTES, BACKEND_SHA256)
            stage_artifact(model, model_copy, manifest["size_bytes"], manifest["sha256"])
            with tarfile.open(archive_copy) as bundle:
                bundle.extractall(backend, filter="data")
            archive_copy.unlink()
        except OSError as error:
            if error.errno in (ENOSPC, EDQUOT):
                raise ValueError(
                    "Free temporary space for the verified CPU assets or select another TMPDIR"
                ) from None
            raise
        executables = list(backend.rglob("llama-completion"))
        if len(executables) != 1:
            raise ValueError("pinned archive must contain one llama-completion binary")
        yield LocalCpuBackend(executables[0], workspace, model_copy, manifest, launch_tools)


def smoke(archive: Path, model: Path) -> dict[str, object]:
    with local_cpu_backend(archive, model) as engine:
        answer = first_answer(engine.complete(PROMPT))
        manifest = engine.manifest
    if answer != EXPECTED:
        raise ValueError(f"expected the first answer token {EXPECTED!r}")
    return {
        "scope": "one synthetic CPU completion, feasibility only",
        "status": "passed",
        "platform": "linux-x86_64",
        "backend": BACKEND,
        "backend_archive_sha256": BACKEND_SHA256,
        "model": manifest["id"],
        "model_revision": manifest["revision"],
        "model_sha256": manifest["sha256"],
        "qualification": manifest["qualification"],
        "completion_network_namespace": "private",
        "context_tokens": CONTEXT_TOKENS,
        "generation_limit": GENERATION_LIMIT,
        "stdout_limit_bytes": MAX_COMPLETION_BYTES,
        "stderr_limit_bytes": MAX_DIAGNOSTIC_BYTES,
        "threads": THREADS,
        "first_answer": answer,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("backend_archive", type=Path)
    parser.add_argument("model_gguf", type=Path)
    arguments = parser.parse_args()
    print(json.dumps(smoke(arguments.backend_archive, arguments.model_gguf), indent=2))


if __name__ == "__main__":
    main()
