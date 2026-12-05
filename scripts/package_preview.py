"""Build a local oouu bundle with immutable Compose image references."""

import argparse
from hashlib import file_digest
import json
from pathlib import Path
import shutil
import subprocess
import tomllib
from tempfile import TemporaryDirectory

from scripts.check_fixture_container import ROOT, WORKER_FILES, build_image
from scripts.check_preview_compose import require_local_docker, require_worker_host


def app_sources(root: Path) -> tuple[str, ...]:
    inventory = (root / "scripts/blueprint-sources.txt").read_text(encoding="utf-8").splitlines()
    return tuple(
        path for path in inventory if path.startswith(("crates/", "apps/ui/", "examples/", "models/catalog/"))
        or path in ("Cargo.toml", "Cargo.lock", "tools/sales-header-evidence-v1.json", "quality/demo-result.json")
    )


def write_bundle_manifest(bundle: Path, root: Path, images: dict[str, str]) -> None:
    with (root / "crates/api/Cargo.toml").open("rb") as source:
        version = tomllib.load(source)["package"]["version"]
    (bundle / "VERSION").write_text(version + "\n", encoding="ascii")
    files = {}
    for entry in sorted(bundle.iterdir()):
        with entry.open("rb") as data:
            files[entry.name] = file_digest(data, "sha256").hexdigest()
    manifest = {
        "schema_version": 1, "version": version, "platform": "linux-x86_64",
        "images": images, "sha256": files,
    }
    (bundle / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    (bundle / "SHA256SUMS").write_text(
        "".join(f"{digest}  {name}\n" for name, digest in files.items()), encoding="ascii",
    )


def package(output: Path, root: Path = ROOT, *, export_images: bool = False) -> None:
    if output.exists() or output.is_symlink():
        raise FileExistsError(f"Choose a new bundle directory. {output} already exists.")
    engine = require_local_docker()
    environment = engine.environment()
    report = require_worker_host(environment, compose=True)
    if report["engine_architecture"] not in {"x86_64", "amd64"}:
        raise SystemExit("Use a Linux x86-64 Docker engine for this preview bundle.")
    app = build_image(root, dockerfile="deploy/app.Dockerfile", files=app_sources(root),
                      network="default", timeout=900, env=environment)
    spreadsheet = build_image(
        root, dockerfile="deploy/packaged-worker.Dockerfile",
        files=(*WORKER_FILES, "scripts/serve_packaged_sales.py", "scripts/forward_packaged_browser.py"), env=environment,
    )
    folder = build_image(
        root, dockerfile="deploy/watched-folder.Dockerfile",
        files=("scripts/serve_watched_folder.py",), env=environment,
    )
    downloader = build_image(
        root, dockerfile="deploy/models.Dockerfile",
        files=("scripts/serve_packaged_models.py", "scripts/cpu_workspace.py", "scripts/download_model.py",
               "scripts/model_transfer.py", "scripts/smoke_local_model.py",
               "models/catalog/qwen2.5-0.5b-q4-k-m.json", "models/catalog/qwen2.5-1.5b-q4-k-m.json"),
        env=environment,
    )
    output.parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(prefix=".oouu-bundle-", dir=output.parent) as staging:
        bundle = Path(staging) / "bundle"
        bundle.mkdir()
        shutil.copyfile(root / "deploy/compose.package.yaml", bundle / "compose.yaml")
        shutil.copyfile(root / "deploy/compose.folder.yaml", bundle / "compose.folder.yaml")
        shutil.copyfile(root / "deploy/compose.models.yaml", bundle / "compose.models.yaml")
        shutil.copy2(root / "deploy/start-oouu", bundle / "start-oouu")
        (bundle / ".env").write_text(
            f"OOUU_APP_IMAGE={app}\nOOUU_SPREADSHEET_IMAGE={spreadsheet}\nOOUU_FOLDER_IMAGE={folder}\n"
            f"OOUU_MODELS_IMAGE={downloader}\n",
            encoding="ascii",
        )
        if export_images:
            subprocess.run(
                ["docker", "image", "save", "--output", str(bundle / "images.tar"), app, spreadsheet, folder, downloader],
                env=environment, timeout=300, check=True,
            )
        write_bundle_manifest(bundle, root, {
            "app": app, "spreadsheet": spreadsheet, "folder": folder, "models": downloader,
        })
        bundle.rename(output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--export-images", action="store_true")
    options = parser.parse_args()
    package(options.output, export_images=options.export_images)
