"""Serve bundled workflow examples through the developer browser interface."""

import argparse
from collections.abc import Callable
from contextlib import closing, nullcontext
from errno import EDQUOT, ENOSPC
import json
import os
from pathlib import Path
import socket
import stat
import subprocess
import sys
from tempfile import TemporaryDirectory
from typing import Literal, TypedDict

from scripts.check_preview_compose import ROOT, completed_artifacts, require_local_docker, require_worker_host
from scripts.import_worker_lease import LeaseError
from scripts.model_storage import ModelStorage, prepare_model_storage
from scripts.sales_import_broker import launch_imports


class Passed[T](TypedDict):
    status: Literal["passed"]
    details: T


class Blocked(TypedDict):
    status: Literal["blocked"]
    action: str


def run_setup_check[T](probe: Callable[[], T]) -> Passed[T] | Blocked:
    try:
        return {"status": "passed", "details": probe()}
    except SystemExit as error:
        return {"status": "blocked", "action": str(error)}


def setup_report(state: Path, model_storage: Passed[ModelStorage] | Blocked) -> dict[str, object]:
    def storage() -> dict[str, str | int]:
        return {"available_bytes": probe_state(state)["available_bytes"]}

    def docker() -> dict[str, str | int]:
        engine = require_local_docker()
        observed = require_worker_host(engine.environment(), compose=False)
        fields = ("engine_version", "engine_memory_bytes", "required_container_memory_bytes")
        return {field: observed[field] for field in fields}

    return {
        "schema_version": 1, "storage": run_setup_check(storage), "docker": run_setup_check(docker),
        "model_storage": model_storage,
    }


def require_posix_state() -> None:
    if os.name != "posix":
        raise SystemExit("Persistent demo state requires POSIX directory permissions.")


def require_private_state(info: os.stat_result) -> None:
    if not stat.S_ISDIR(info.st_mode) or info.st_uid != os.geteuid() or info.st_mode & 0o077:
        raise SystemExit("Choose a private demo state directory owned by the current user.")


def private_state_directory(directory: Path) -> Path:
    require_posix_state()
    directory = directory.absolute()
    try:
        directory.mkdir(mode=0o700, exist_ok=True)
        info = directory.lstat()
    except OSError as error:
        raise SystemExit(f"Could not prepare the demo state directory. {error.strerror}.") from error
    require_private_state(info)
    return directory


def probe_state(directory: Path | None) -> dict[str, str | int]:
    require_posix_state()
    try:
        import sqlite3
    except ImportError:
        raise SystemExit("Use a Python build with SQLite support to run the preview preflight.") from None
    try:
        if directory is not None:
            directory = directory.absolute()
            try:
                require_private_state(directory.lstat())
            except FileNotFoundError:
                directory = directory.parent

        with TemporaryDirectory(prefix=".oouu-state-check-", dir=directory) as scratch:
            space = os.statvfs(scratch)
            database = Path(scratch) / "probe.sqlite3"
            with closing(sqlite3.connect(database, timeout=1.0)) as connection:
                if connection.execute("PRAGMA journal_mode = WAL").fetchone() != ("wal",):
                    raise SystemExit("Choose a local state directory that supports SQLite WAL.")
                connection.execute("PRAGMA synchronous = FULL")
                with connection:
                    connection.execute("CREATE TABLE probe (value INTEGER NOT NULL)")
                    connection.execute("INSERT INTO probe VALUES (1)")
    except (OSError, sqlite3.Error) as error:
        full = (error.errno in (ENOSPC, EDQUOT) if isinstance(error, OSError)
                else getattr(error, "sqlite_errorcode", None) == sqlite3.SQLITE_FULL)
        if full:
            raise SystemExit("Free space on the filesystem where OOUU will save state.") from None
        raise SystemExit("Choose a writable local directory for OOUU state.") from None
    return {"available_bytes": space.f_bavail * space.f_frsize, "journal_mode": "wal"}


def validate_state_option(demos_only: bool, directory: Path | None) -> None:
    if directory is not None and not demos_only:
        raise SystemExit("Select --demos-only to use a persistent demo state directory.")


def preflight(*, demos_only: bool, state_dir: Path | None, imports: bool) -> dict[str, object]:
    """Check host prerequisites without building assets or starting the preview."""
    validate_state_option(demos_only, state_dir)
    state = probe_state(state_dir)
    try:
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as listener:
            listener.bind(("127.0.0.1", 0))
            listener.listen(1)
    except OSError:
        raise SystemExit("Allow OOUU to listen on the local loopback interface (127.0.0.1).") from None

    report: dict[str, object] = {
        "scope": "browser preview host prerequisites", "status": "passed", "state": state, "loopback": "passed",
    }
    if imports or not demos_only:
        engine = require_local_docker()
        report["docker"] = require_worker_host(engine.environment(), compose=not demos_only)
    return report


def launch(
    root: Path = ROOT, *, demos_only: bool = False, state_dir: Path | None = None,
    imports: bool = False, setup: bool = False, model_directory: Path | None = None,
) -> int:
    if setup and imports:
        raise SystemExit("Choose --setup to check prerequisites or --imports to start spreadsheet imports.")
    if model_directory is not None and not setup:
        raise SystemExit("Select --setup to choose a model directory.")
    demos_only = demos_only or setup
    validate_state_option(demos_only, state_dir)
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
            if setup:
                model_storage = run_setup_check(lambda: prepare_model_storage(root, model_directory))
                payload = json.dumps(setup_report(Path(artifacts), model_storage)).encode("utf-8")
                return subprocess.run([*command, "--setup-report"], input=payload, cwd=root, check=False).returncode
            return subprocess.run(command, cwd=root, check=False).returncode
    except LeaseError as error:
        raise SystemExit(str(error)) from None
    except KeyboardInterrupt:
        return 130


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    action = parser.add_mutually_exclusive_group()
    action.add_argument("--preflight", action="store_true", help="check host prerequisites for this preview mode")
    action.add_argument("--setup", action="store_true", help="review local prerequisites and download evaluation models")
    parser.add_argument("--demos-only", action="store_true", help="serve the bundled examples")
    parser.add_argument("--state-dir", type=Path, help="keep demo runs and the latest import receipt in the chosen directory")
    parser.add_argument("--imports", action="store_true", help="enable one isolated sales import at a time")
    parser.add_argument("--model-directory", type=Path, help="use a private model directory in setup mode")
    options = parser.parse_args()
    if options.preflight:
        if options.model_directory is not None:
            parser.error("--model-directory requires --setup")
        print(json.dumps(preflight(demos_only=options.demos_only, state_dir=options.state_dir,
                                   imports=options.imports), indent=2))
    else:
        sys.exit(launch(demos_only=options.demos_only, state_dir=options.state_dir,
                        imports=options.imports, setup=options.setup, model_directory=options.model_directory))
