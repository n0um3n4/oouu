"""Build the offline Rust fixture image from its declared source inventory."""

from pathlib import Path

from scripts.check_fixture_container import ROOT, build_image


DOCKERFILE = "deploy/preview-core.Dockerfile"
CORE_BUILD_TIMEOUT_SECONDS = 900
INPUTS = (
    "Cargo.toml",
    "Cargo.lock",
    "crates/api/Cargo.toml",
    "crates/core/Cargo.toml",
    "examples/sales.fixture.csv",
    "examples/spreadsheet_report_deterministic.json",
    "models/catalog/qwen2.5-0.5b-q4-k-m.json",
    "models/catalog/qwen2.5-1.5b-q4-k-m.json",
    "quality/demo-result.json",
    "tools/sales-header-evidence-v1.json",
)


def build_core(root: Path = ROOT, *, env: dict[str, str] | None = None) -> str:
    inventory = (root / "scripts/blueprint-sources.txt").read_text(encoding="utf-8").splitlines()
    rust_sources = tuple(
        name for name in inventory if name.startswith("crates/core/src/") and name.endswith(".rs")
    )
    demo_fixtures = tuple(name for name in inventory if name.startswith("examples/demos/"))
    return build_image(root, dockerfile=DOCKERFILE, files=(*INPUTS, *rust_sources, *demo_fixtures),
                       network="default", timeout=CORE_BUILD_TIMEOUT_SECONDS, env=env)


if __name__ == "__main__":
    print(build_core())
