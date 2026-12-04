"""Serve bundled workflow examples through the developer browser interface."""

import argparse
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

from scripts.check_preview_compose import ROOT, completed_artifacts


def launch(root: Path = ROOT, *, demos_only: bool = False) -> int:
    binary = root / "target/debug/oouu-api"
    ui = root / "apps/ui/dist"
    if not binary.is_file() or not ui.is_dir():
        raise SystemExit("Build the local browser preview with make browser-demos or make compose-browser-preview.")
    prepared = TemporaryDirectory(prefix="oouu-browser-demos-") if demos_only else completed_artifacts(root)
    try:
        with prepared as artifacts:
            print("Open the loopback URL and enter the pairing code. Press Ctrl-C to stop.", flush=True)
            return subprocess.run(
                [binary, "0", Path(artifacts), ui, "--run-demos"], cwd=root, check=False,
            ).returncode
    except KeyboardInterrupt:
        return 130


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--demos-only", action="store_true", help="use a fresh journal for bundled examples")
    sys.exit(launch(demos_only=parser.parse_args().demos_only))
