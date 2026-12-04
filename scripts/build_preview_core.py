"""Build the offline Rust fixture image from its declared source inventory."""

from pathlib import Path

from scripts.check_fixture_container import ROOT, build_image


DOCKERFILE = "deploy/preview-core.Dockerfile"
INPUTS = (
    "Cargo.toml",
    "Cargo.lock",
    "crates/api/Cargo.toml",
    "crates/api/src/main.rs",
    "crates/core/Cargo.toml",
    "examples/sales.fixture.csv",
    "examples/spreadsheet_report_deterministic.json",
    "models/catalog/qwen2.5-0.5b-q4-k-m.json",
    "quality/demo-result.json",
)


def build_core(root: Path = ROOT) -> str:
    inventory = (root / "scripts/blueprint-sources.txt").read_text(encoding="utf-8").splitlines()
    rust_sources = tuple(
        name for name in inventory if name.startswith("crates/core/src/") and name.endswith(".rs")
    )
    return build_image(root, dockerfile=DOCKERFILE, files=(*INPUTS, *rust_sources),
                       network="default", timeout=420)


if __name__ == "__main__":
    print(build_core())
