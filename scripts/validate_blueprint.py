#!/usr/bin/env python3
"""Check delivered contracts, documentation links, and backlog structure."""

from pathlib import Path
import json
import re
import sys
from urllib.parse import unquote

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

from tools.spec_harness import (  # noqa: E402
    SpecError, residency_peaks, validate_model_manifest, validate_workflow,
)


def validate_examples() -> dict:
    try:
        from jsonschema import Draft202012Validator
    except ImportError as exc:
        raise RuntimeError("jsonschema is required: run make bootstrap") from exc
    mappings = {
        "spreadsheet_report_draft.json": "workflow.schema.json",
        "spreadsheet_report_deterministic.json": "workflow.schema.json",
        "spreadsheet_report_email.json": "workflow.schema.json",
        "demos/workflow.json": "workflow.schema.json",
        "model_manifest.fixture.json": "model-manifest.schema.json",
        "model_residency.fixture.json": "residency-plan.schema.json",
    }
    documents = {}
    for example, schema_file in mappings.items():
        document = json.loads((ROOT / "examples" / example).read_text())
        schema = json.loads((ROOT / "schemas" / schema_file).read_text())
        Draft202012Validator.check_schema(schema)
        Draft202012Validator(schema).validate(document)
        documents[example] = document
    for filename, schema_file in mappings.items():
        if schema_file == "workflow.schema.json":
            validate_workflow(documents[filename])
    manifest = documents["model_manifest.fixture.json"]
    validate_model_manifest(manifest)
    try:
        validate_model_manifest(manifest, production=True)
    except SpecError:
        pass
    else:
        raise AssertionError("synthetic model was accepted for production")
    peaks = residency_peaks(documents["model_residency.fixture.json"])
    return {"schema_examples": len(mappings), "hypothetical_residency_mib": peaks}


def validate_docs() -> dict:
    documents = list(ROOT.glob("*.md")) + list((ROOT / "docs").rglob("*.md"))
    documents += list((ROOT / "quality").glob("*.md"))
    checked_links = 0
    for path in documents:
        text = path.read_text(encoding="utf-8")
        in_fence = False
        visible = []
        for line in text.splitlines():
            if line.lstrip().startswith("```"):
                in_fence = not in_fence
            elif not in_fence:
                visible.append(line)
        if in_fence:
            raise AssertionError(f"unclosed code fence: {path.relative_to(ROOT)}")
        for target in re.findall(r"\[[^\]]*\]\(([^)]+)\)", "\n".join(visible)):
            target = target.split(' "', 1)[0]
            if target.startswith(("http:", "https:", "mailto:", "#")):
                continue
            relative = unquote(target.split("#", 1)[0])
            if not relative:
                continue
            resolved = (path.parent / relative).resolve()
            if not resolved.is_relative_to(ROOT) or not resolved.exists():
                raise AssertionError(f"broken/local escape link in {path.name}: {target}")
            checked_links += 1
    return {"markdown_documents": len(documents), "local_links": checked_links}


def count_indexed_records(folder: Path, prefix: str, minimum: int) -> int:
    names = {record.name for record in folder.glob(f"{prefix}-*.md")}
    expected = {f"{prefix}-{number:03}.md" for number in range(1, len(names) + 1)}
    index = (folder / "README.md").read_text(encoding="utf-8")
    indexed = re.findall(rf"\]\(({prefix}-\d{{3}}\.md)\)", index)
    if len(names) < minimum or names != expected or sorted(indexed) != sorted(names):
        raise AssertionError(f"expected at least {minimum} consecutively numbered {prefix}s, each indexed once")
    return len(names)


def validate_backlog() -> dict:
    text = (ROOT / "docs" / "BACKLOG.md").read_text()
    epics = re.findall(r"^## (E\d{2}) —", text, flags=re.M)
    chunks = re.split(r"^### (US-\d{2}-\d{2}) — [^\n]+\n", text, flags=re.M)
    stories = {chunks[i]: chunks[i + 1].split("\n## ", 1)[0] for i in range(1, len(chunks), 2)}
    if len(epics) != 18 or len(stories) != 90 or len(chunks[1::2]) != 90:
        raise AssertionError("expected 18 epics and 90 unique stories")
    graph = {}
    milestones = {}
    for story_id, body in stories.items():
        for field in ("Acceptance", "Dependencies", "Verification", "Planning", "Status"):
            if f"**{field}:**" not in body:
                raise AssertionError(f"{story_id} missing {field}")
        acceptance = body.split("**Acceptance:**", 1)[1].split("\n\n", 1)[0].lower()
        if not all(word in acceptance for word in ("given", "when", "then")):
            raise AssertionError(f"{story_id} lacks Given/When/Then")
        dependencies = body.split("**Dependencies:**", 1)[1].split("\n", 1)[0]
        graph[story_id] = re.findall(r"US-\d{2}-\d{2}", dependencies)
        match = re.search(r"first completion target M(\d)", body)
        if match is None:
            raise AssertionError(f"{story_id} missing milestone")
        milestones[story_id] = int(match.group(1))
    visiting, visited = set(), set()

    def visit(story_id):
        if story_id in visiting:
            raise AssertionError("backlog dependency cycle")
        if story_id in visited:
            return
        visiting.add(story_id)
        for dependency in graph[story_id]:
            if dependency not in stories:
                raise AssertionError(f"unknown story dependency {dependency}")
            if milestones[dependency] > milestones[story_id]:
                raise AssertionError(f"later milestone blocks {story_id}")
            visit(dependency)
        visiting.remove(story_id)
        visited.add(story_id)

    for story_id in stories:
        visit(story_id)
    rfcs = count_indexed_records(ROOT / "docs" / "rfcs", "RFC", 8)
    adrs = count_indexed_records(ROOT / "docs" / "adrs", "ADR", 17)
    return {"epics": len(epics), "stories": len(stories),
            "dependency_edges": sum(map(len, graph.values())),
            "rfcs": rfcs, "adrs": adrs}


def main() -> None:
    result = {"scope": "blueprint contracts and documents only", "status": "passed"}
    result.update(validate_examples())
    result.update(validate_docs())
    result.update(validate_backlog())
    output = ROOT / "quality" / "blueprint-checks.json"
    output.write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
