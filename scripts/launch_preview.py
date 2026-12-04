"""Serve the verified offline sales fixture through the developer browser UI."""

from pathlib import Path
import subprocess
import sys

from scripts.check_preview_compose import ROOT, completed_artifacts


def launch(root: Path = ROOT) -> int:
    binary = root / "target/debug/oouu-api"
    ui = root / "apps/ui/dist"
    if not binary.is_file() or not ui.is_dir():
        raise SystemExit("Build the local browser preview with make compose-browser-preview.")
    try:
        with completed_artifacts(root) as artifacts:
            print("Open the loopback URL and enter the pairing code. Press Ctrl-C to stop.", flush=True)
            return subprocess.run(
                [binary, "0", artifacts, ui], cwd=root, check=False,
            ).returncode
    except KeyboardInterrupt:
        return 130


if __name__ == "__main__":
    sys.exit(launch())
