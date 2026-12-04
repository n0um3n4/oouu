"""Serve bundled workflow examples through the developer browser interface."""

import argparse
from contextlib import nullcontext
import os
from pathlib import Path
import stat
import subprocess
import sys
from tempfile import TemporaryDirectory

from scripts.check_preview_compose import ROOT, completed_artifacts
from scripts.import_worker_lease import LeaseError
from scripts.sales_import_broker import launch_imports


def private_state_directory(directory: Path) -> Path:
    if os.name != "posix":
        raise SystemExit("Persistent demo state requires POSIX directory permissions.")
    directory = directory.absolute()
    try:
        directory.mkdir(mode=0o700, exist_ok=True)
        info = directory.lstat()
    except OSError as error:
        raise SystemExit(f"Could not prepare the demo state directory. {error.strerror}.") from error
    if not stat.S_ISDIR(info.st_mode) or info.st_uid != os.geteuid() or info.st_mode & 0o077:
        raise SystemExit("Choose a private demo state directory owned by the current user.")
    return directory


def launch(
    root: Path = ROOT, *, demos_only: bool = False, state_dir: Path | None = None, imports: bool = False,
) -> int:
    if state_dir is not None and not demos_only:
        raise SystemExit("Select --demos-only to use a persistent demo state directory.")
    binary = root / "target/debug/oouu-api"
    ui = root / "apps/ui/dist"
    if not binary.is_file() or not ui.is_dir():
        raise SystemExit("Build the local browser preview with make browser-demos or make compose-browser-preview.")
    if state_dir is not None:
        prepared = nullcontext(private_state_directory(state_dir))
    elif demos_only:
        prepared = TemporaryDirectory(prefix="oouu-browser-demos-")
    else:
        prepared = completed_artifacts(root)
    try:
        with prepared as artifacts:
            print("Open the loopback URL and enter the pairing code. Press Ctrl-C to stop.", flush=True)
            command = [binary, "0", Path(artifacts), ui, "--run-demos"]
            if imports:
                return launch_imports(root, command, Path(artifacts), retain=state_dir is not None)
            return subprocess.run(command, cwd=root, check=False).returncode
    except LeaseError as error:
        raise SystemExit(str(error)) from None
    except KeyboardInterrupt:
        return 130


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--demos-only", action="store_true", help="serve the bundled examples")
    parser.add_argument("--state-dir", type=Path, help="keep demo runs and the latest import receipt in the chosen directory")
    parser.add_argument("--imports", action="store_true", help="enable one isolated sales import at a time")
    options = parser.parse_args()
    sys.exit(launch(demos_only=options.demos_only, state_dir=options.state_dir, imports=options.imports))
