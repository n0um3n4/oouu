#!/usr/bin/env python3
"""Produce a portable guide and deterministic source archive after validation.

Review changes to blueprint-sources.txt when adding distributable inputs.
"""

from hashlib import sha256
import json
from pathlib import Path
import re
import zipfile

ROOT = Path(__file__).resolve().parents[1]
DIST = ROOT / "dist"
INVENTORY = "scripts/blueprint-sources.txt"
ZIP_PREFIX = "local-agent-workflows-blueprint/"
ZIP_TIMESTAMP = (2026, 12, 3, 0, 0, 0)


def source_files(root: Path) -> dict[str, Path]:
    inventory = root / INVENTORY
    if inventory.is_symlink() or inventory.parent.is_symlink():
        raise ValueError("Source inventory must be a regular file")
    names = inventory.read_text(encoding="utf-8").splitlines()
    if not names or len(set(names)) != len(names):
        raise ValueError("Source inventory must be nonempty and contain unique paths")
    files = {}
    for name in sorted(names):
        relative = Path(name)
        if (relative.is_absolute() or relative.as_posix() != name or "\\" in name
                or ".." in relative.parts or name == "DELIVERY_MANIFEST.json"):
            raise ValueError(f"Invalid archive path: {name!r}")
        path = root / relative
        if path.resolve() != path or not path.is_file():
            raise ValueError(f"Archive source must be a regular file under the root: {name}")
        files[name] = path
    return files


def anchor(path: str) -> str:
    return "document-" + re.sub(r"[^a-z0-9]+", "-", path.lower()).strip("-")


def rewrite_links(text: str, origin: Path) -> str:
    def replace(match):
        label, destination = match.group(1), match.group(2)
        if destination.startswith(("http:", "https:", "mailto:", "#")):
            return match.group(0)
        local = destination.split("#", 1)[0]
        target = (origin.parent / local).resolve()
        if target.is_relative_to(ROOT) and target.suffix == ".md":
            return f"[{label}](#{anchor(target.relative_to(ROOT).as_posix())})"
        return f"{label} (included in the source ZIP: `{destination}`)"
    return re.sub(r"\[([^\]]*)\]\(([^)]+)\)", replace, text)


def main() -> None:
    files = source_files(ROOT)
    checks = json.loads(files["quality/blueprint-checks.json"].read_text(encoding="utf-8"))
    if checks.get("status") != "passed":
        raise AssertionError("validate the blueprint before packaging")
    ordered = ["README.md"]
    names = ["PRODUCT_REQUIREMENTS", "HARDWARE_AND_AUDIENCE", "DEPLOYMENT_AND_UX",
             "ARCHITECTURE", "PROTOCOLS", "MODEL_STRATEGY", "ROADMAP", "BACKLOG",
             "ACCEPTANCE_MATRIX", "DEVELOPER_WORKFLOW"]
    ordered += [f"docs/{name}.md" for name in names]
    for folder in ("rfcs", "adrs", "engineering"):
        ordered.extend(
            name for name in files
            if Path(name).parent == Path("docs") / folder and name.endswith(".md")
        )
    ordered += ["docs/SOURCES.md", "quality/VALIDATION_REPORT.md",
                "AGENTS.md", "CONTRIBUTING.md", "SECURITY.md"]
    sections = ["# Local Agent Workflows — complete engineering guide\n",
                "Revision 0.1 · 2026-12-03. Proposed framework; tested specification scaffold only.\n",
                "The companion ZIP contains editable source files, schemas, examples, tests, and Makefile. "
                "This guide consolidates the full planning documents. No production runtime is implemented.\n",
                "## Documents\n"]
    for name in ordered:
        sections.append(f"- [{name}](#{anchor(name)})")
    for name in ordered:
        path = files[name]
        sections += [f'\n---\n\n<a id="{anchor(name)}"></a>\n',
                     f"**Source document: `{name}`**\n",
                     rewrite_links(path.read_text(encoding="utf-8"), path)]
    DIST.mkdir(exist_ok=True)
    guide = DIST / "LOCAL_AGENT_FRAMEWORK_BLUEPRINT.md"
    guide.write_text("\n".join(sections), encoding="utf-8")
    archive = DIST / "local-agent-workflows-blueprint.zip"
    inventory = []
    with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as bundle:
        for name, path in files.items():
            data = path.read_bytes()
            inventory.append({"path": name, "size_bytes": len(data),
                              "sha256": sha256(data).hexdigest()})
            info = zipfile.ZipInfo(ZIP_PREFIX + name, ZIP_TIMESTAMP)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = 0o100644 << 16
            bundle.writestr(info, data)
        info = zipfile.ZipInfo(ZIP_PREFIX + "DELIVERY_MANIFEST.json", ZIP_TIMESTAMP)
        info.compress_type = zipfile.ZIP_DEFLATED
        bundle.writestr(info, json.dumps(inventory, indent=2) + "\n")
    with zipfile.ZipFile(archive) as bundle:
        if bundle.testzip() is not None:
            raise AssertionError("archive integrity check failed")
    print(json.dumps({"source_files":len(files), "guide":str(guide),
                      "guide_bytes":guide.stat().st_size, "zip":str(archive),
                      "zip_bytes":archive.stat().st_size}, indent=2))


if __name__ == "__main__":
    main()
