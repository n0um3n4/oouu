"""Prepare an offline release archive and an OpenSSH signature."""

import argparse
import gzip
from hashlib import file_digest
import json
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
from tempfile import TemporaryDirectory


PAYLOAD = (
    ".env", "VERSION", "compose.folder.yaml", "compose.models.yaml", "compose.yaml",
    "images.tar", "start-oouu",
)
RECEIPTS = ("SHA256SUMS", "manifest.json")
NAMESPACE = "oouu-release-v1"
VERSION = re.compile(r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)(?:-rc\.[1-9][0-9]*)?")
IMAGE_ID = re.compile(r"sha256:[0-9a-f]{64}")
MAX_BYTES = 2 * 1024**3


def validate_bundle(bundle: Path) -> str:
    manifest = json.loads((bundle / "manifest.json").read_text(encoding="utf-8"))
    version = (bundle / "VERSION").read_text(encoding="ascii").strip()
    if not VERSION.fullmatch(version) or len(version) > 32:
        raise ValueError("The bundle has an invalid release version.")
    if (manifest["version"], manifest["platform"], manifest["schema_version"]) != (version, "linux-x86_64", 1):
        raise ValueError("The bundle metadata does not match this release.")
    images = manifest["images"]
    if set(images) != {"app", "spreadsheet", "folder", "models"} or not all(
        IMAGE_ID.fullmatch(digest) for digest in images.values()
    ):
        raise ValueError("The release needs four immutable image IDs.")
    if sum((bundle / name).stat().st_size for name in PAYLOAD + RECEIPTS) > MAX_BYTES:
        raise ValueError("The release exceeds the archive limit.")
    hashes = {}
    for name in PAYLOAD:
        with (bundle / name).open("rb") as content:
            hashes[name] = file_digest(content, "sha256").hexdigest()
    expected_sums = "".join(f"{digest}  {name}\n" for name, digest in hashes.items())
    if hashes != manifest["sha256"] or expected_sums != (bundle / "SHA256SUMS").read_text(encoding="ascii"):
        raise ValueError("The bundle did not match its checksums.")
    return version


def archive_bundle(bundle: Path, archive: Path) -> None:
    with archive.open("xb") as output, gzip.GzipFile(filename="", fileobj=output, mode="wb", mtime=0) as compressed:
        with tarfile.open(fileobj=compressed, mode="w|", format=tarfile.USTAR_FORMAT) as files:
            for name in sorted(PAYLOAD + RECEIPTS):
                source = bundle / name
                entry = tarfile.TarInfo(name)
                entry.size = source.stat().st_size
                entry.mode = 0o755 if name == "start-oouu" else 0o644
                with source.open("rb") as content:
                    files.addfile(entry, content)


def package_release(bundle: Path, output: Path, signing_key: Path) -> str:
    if output.exists() or output.is_symlink():
        raise FileExistsError("Choose a new release output directory.")
    with TemporaryDirectory(prefix=".oouu-sign-", dir=output.parent) as temporary:
        staging = Path(temporary)
        snapshot = staging / "bundle"
        snapshot.mkdir()
        for name in PAYLOAD + RECEIPTS:
            source = bundle / name
            if source.is_symlink() or not source.is_file() or source.stat().st_size > MAX_BYTES:
                raise ValueError(f"Expected a bounded regular bundle file named {name}.")
            shutil.copyfile(source, snapshot / name)
        version = validate_bundle(snapshot)
        release = staging / "release"
        release.mkdir()
        archive = release / f"oouu-{version}-linux-x86_64.tar.gz"
        archive_bundle(snapshot, archive)
        if archive.stat().st_size > MAX_BYTES:
            raise ValueError("The release exceeds the archive limit.")
        with archive.open("rb") as data, archive.with_suffix(".gz.sig").open("xb") as signature:
            subprocess.run(
                ["ssh-keygen", "-Y", "sign", "-f", str(signing_key), "-n", NAMESPACE],
                stdin=data, stdout=signature, timeout=300, check=True,
            )
        release.rename(output)
    return version


def main(arguments: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bundle", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--signing-key", type=Path, required=True)
    args = parser.parse_args(arguments)
    try:
        version = package_release(args.bundle, args.output, args.signing_key)
    except (OSError, ValueError, TypeError, KeyError, subprocess.SubprocessError) as error:
        parser.exit(1, f"Release preparation failed. {error}\n")
    print(f"Signed Linux release {version} in {args.output}")


if __name__ == "__main__":
    main()
