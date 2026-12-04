#!/usr/bin/env python3
"""Run one bounded CPU completion using previously downloaded public assets."""

import argparse
from collections.abc import Iterator
from contextlib import contextmanager, suppress
from dataclasses import dataclass
from enum import StrEnum
from hashlib import file_digest
import json
import os
from pathlib import Path
import platform
import re
from selectors import DefaultSelector, EVENT_READ
from signal import SIGKILL
import subprocess
import tarfile
from tempfile import TemporaryDirectory
from time import monotonic


ROOT = Path(__file__).resolve().parents[1]
CATALOG = ROOT / "models" / "catalog"
BACKEND = "llama.cpp b12972"
BACKEND_BYTES = 23_771_043
BACKEND_SHA256 = "8d3429e98b01976314212e41a2b710ecddccf3323692f3e6bb6e7ce6d628f639"
CONTEXT_TOKENS = 512
GENERATION_LIMIT = 24
THREADS = 2
COMPLETION_TIMEOUT_SECONDS = 40
MAX_COMPLETION_BYTES = 64 * 1024
MAX_DIAGNOSTIC_BYTES = 256 * 1024
PROMPT = (
    "Return the final word in this sequence: first apple, then banana, "
    "finally cherry. Answer:"
)
EXPECTED = "cherry"


class CpuCandidate(StrEnum):
    SMALL = "qwen2.5-0.5b-q4-k-m"
    REFERENCE = "qwen2.5-1.5b-q4-k-m"


def check_artifact(path: Path, size: int, expected: str) -> None:
    if path.stat().st_size != size:
        raise ValueError(f"{path.name} does not match the pinned byte length")
    with path.open("rb") as source:
        actual = file_digest(source, "sha256").hexdigest()
    if actual != expected:
        raise ValueError(f"{path.name} does not match the pinned SHA-256")


def first_answer(stdout: str) -> str:
    _before, marker, completion = stdout.partition(PROMPT)
    match = re.match(r"\s*([A-Za-z]+)\b", completion)
    if not marker or match is None:
        raise ValueError("backend did not emit a completion after the synthetic prompt")
    return match.group(1).lower()


def run_completion(command: list[str], *, directory: Path, environment: dict[str, str]) -> str:
    deadline = monotonic() + COMPLETION_TIMEOUT_SECONDS
    output = bytearray()
    diagnostics = bytearray()
    with subprocess.Popen(
        command, cwd=directory, env=environment, start_new_session=True,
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
    directory: Path
    model: Path
    manifest: dict[str, object]

    def complete(self, prompt: str, *, grammar: str | None = None) -> str:
        command = [
            str(self.executable), "--offline", "-m", str(self.model.resolve()),
            "-c", str(CONTEXT_TOKENS), "-t", str(THREADS), "-ngl", "0", "--temp", "0",
            "-n", str(GENERATION_LIMIT), "--no-conversation", "-p", prompt,
        ]
        if grammar is not None:
            command.extend(["--grammar", grammar])
        return run_completion(
            command, directory=self.directory,
            environment={"LD_LIBRARY_PATH": str(self.executable.parent), "HOME": str(self.directory),
                         "LANG": "C", "HF_HUB_OFFLINE": "1"},
        )


@contextmanager
def local_cpu_backend(
    archive: Path, model: Path, *, candidate: CpuCandidate = CpuCandidate.SMALL,
) -> Iterator[LocalCpuBackend]:
    if (platform.system(), platform.machine()) != ("Linux", "x86_64"):
        raise ValueError("the pinned backend smoke requires Linux x86_64")
    manifest = json.loads((CATALOG / f"{candidate.value}.json").read_text(encoding="utf-8"))
    check_artifact(archive, BACKEND_BYTES, BACKEND_SHA256)
    check_artifact(model, manifest["size_bytes"], manifest["sha256"])

    with TemporaryDirectory(prefix="oouu-cpu-smoke-") as directory:
        sandbox = Path(directory)
        with tarfile.open(archive) as bundle:
            bundle.extractall(sandbox, filter="data")
        executables = list(sandbox.rglob("llama-completion"))
        if len(executables) != 1:
            raise ValueError("pinned archive must contain one llama-completion binary")
        yield LocalCpuBackend(executables[0], sandbox, model, manifest)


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
