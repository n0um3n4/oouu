"""Prepare the private model destination for the Linux setup session."""

import os
from pathlib import Path
from platform import machine
from shutil import which
import sys
from typing import TypedDict

from scripts.cpu_workspace import directory_fd, private_directory
from scripts.download_model import cache_identity, free_bytes


class DownloadTools(TypedDict):
    source: str
    python: str
    setpriv: str
    cache_identity: str


class ModelStorage(TypedDict):
    directory: str
    available_bytes: int
    tools: DownloadTools


def prepare_model_storage(root: Path, directory: Path | None) -> ModelStorage:
    if (sys.platform, machine()) != ("linux", "x86_64"):
        raise SystemExit("Model downloads are available on Linux x86-64.")
    setpriv = which("setpriv", path=os.defpath)
    if setpriv is None:
        raise SystemExit("Install util-linux with setpriv to enable model downloads.")

    try:
        destination = (directory or Path.home() / ".local/share/oouu/models").absolute()
        destination.mkdir(mode=0o700, parents=True, exist_ok=True)
        with directory_fd(destination) as descriptor:
            if not private_directory(descriptor):
                raise SystemExit("Choose a model directory you own with permissions 0700.")
            return {
                "directory": str(destination),
                "available_bytes": free_bytes(descriptor),
                "tools": {
                    "source": str(root.resolve(strict=True)),
                    "python": str(Path(sys.executable).resolve(strict=True)),
                    "setpriv": setpriv,
                    "cache_identity": cache_identity(descriptor),
                },
            }
    except (OSError, RuntimeError):
        raise SystemExit("Choose a writable local model directory.") from None
