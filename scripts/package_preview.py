"""Build a local oouu bundle with immutable Compose image references."""

import argparse
from hashlib import file_digest, sha256
import json
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tomllib
from tempfile import TemporaryDirectory

from scripts.check_fixture_container import ROOT, WORKER_FILES, build_image
from scripts.check_preview_compose import require_local_docker, require_worker_host


def tag_image(role: str, image: str, environment: dict[str, str]) -> tuple[str, str]:
    image_id = subprocess.check_output(
        ["docker", "image", "inspect", "--format", "{{.Id}}", image],
        env=environment, timeout=10, text=True,
    ).strip()
    if not re.fullmatch(r"sha256:[0-9a-f]{64}", image_id):
        raise ValueError("Docker did not report an immutable image ID.")
    reference = f"oouu-local/{role}:sha256-{image_id.removeprefix('sha256:')}"
    subprocess.run(["docker", "image", "tag", image, reference],
                   env=environment, timeout=10, check=True)
    return reference, image_id


def exported_image_pins(archive: Path, tagged: dict[str, tuple[str, str]]) -> dict[str, tuple[str, ...]]:
    references = {f"docker.io/{reference}": (role, image_id)
                  for role, (reference, image_id) in tagged.items()}
    pins = {}
    with tarfile.open(archive) as images:
        index = json.load(images.extractfile("index.json"))
        for descriptor in index["manifests"]:
            name = descriptor["annotations"]["io.containerd.image.name"]
            role, expected = references[name]
            manifest_id = descriptor["digest"]
            manifest_bytes = images.extractfile("blobs/" + manifest_id.replace(":", "/")).read()
            if manifest_id != "sha256:" + sha256(manifest_bytes).hexdigest():
                raise ValueError("Docker exported an image manifest with the wrong digest.")
            configuration_id = json.loads(manifest_bytes)["config"]["digest"]
            if role in pins or expected not in (configuration_id, manifest_id):
                raise ValueError("Docker exported a duplicate or incorrect pinned image.")
            pins[role] = (configuration_id, manifest_id)
    if pins.keys() != tagged.keys():
        raise ValueError("Docker did not export all the pinned images.")
    return pins


def app_sources(root: Path) -> tuple[str, ...]:
    inventory = (root / "scripts/blueprint-sources.txt").read_text(encoding="utf-8").splitlines()
    return tuple(
        path for path in inventory if path.startswith(("crates/", "apps/ui/", "examples/", "models/catalog/"))
        or path in ("Cargo.toml", "Cargo.lock", "LICENSE", "tools/sales-header-evidence-v1.json", "quality/demo-result.json")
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
        files=(*WORKER_FILES, "scripts/serve_packaged_sales.py", "scripts/forward_packaged_browser.py"),
        network="default", env=environment,
    )
    folder = build_image(
        root, dockerfile="deploy/watched-folder.Dockerfile",
        files=("scripts/serve_watched_folder.py",), network="default", env=environment,
    )
    downloader = build_image(
        root, dockerfile="deploy/models.Dockerfile",
        files=("scripts/serve_packaged_models.py", "scripts/cpu_workspace.py", "scripts/download_model.py",
               "scripts/model_transfer.py", "scripts/smoke_local_model.py",
               "models/catalog/qwen2.5-0.5b-q4-k-m.json", "models/catalog/qwen2.5-1.5b-q4-k-m.json"),
        network="default", env=environment,
    )
    images = {"app": app, "spreadsheet": spreadsheet, "folder": folder, "models": downloader}
    tagged = {role: tag_image(role, image, environment) for role, image in images.items()}
    output.parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(prefix=".oouu-bundle-", dir=output.parent) as staging:
        bundle = Path(staging) / "bundle"
        bundle.mkdir()
        shutil.copyfile(root / "deploy/compose.package.yaml", bundle / "compose.yaml")
        shutil.copyfile(root / "deploy/compose.folder.yaml", bundle / "compose.folder.yaml")
        shutil.copyfile(root / "deploy/compose.models.yaml", bundle / "compose.models.yaml")
        shutil.copy2(root / "deploy/start-oouu", bundle / "start-oouu")
        pins = {role: (image_id,) for role, (_, image_id) in tagged.items()}
        if export_images:
            subprocess.run(
                ["docker", "image", "save", "--output", str(bundle / "images.tar"),
                 *(reference for reference, _ in tagged.values())],
                env=environment, timeout=300, check=True,
            )
            pins = exported_image_pins(bundle / "images.tar", tagged)
        (bundle / ".env").write_text(
            "".join(f"OOUU_{role.upper()}_IMAGE={reference}\nOOUU_{role.upper()}_PINS={','.join(pins[role])}\n"
                    for role, (reference, _) in tagged.items()),
            encoding="ascii",
        )
        write_bundle_manifest(bundle, root, {role: digests[0] for role, digests in pins.items()})
        bundle.rename(output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--export-images", action="store_true")
    options = parser.parse_args()
    package(options.output, export_images=options.export_images)
