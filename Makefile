.DEFAULT_GOAL := help
SHELL := /bin/sh
PYTHON ?= $(if $(wildcard .venv/bin/python),.venv/bin/python,python3)

.PHONY: package-preview package-preview-check help bootstrap test test-spec validate docs-check lint check demo coverage package clean \
        runtime-check rust-check rust-coverage rust-demo worker-check ui-check benchmark docker-check \
        fixture-worker-check fixture-worker-coverage compose-preview-check ui-preview-check \
        compose-browser-preview demos browser-demos browser-setup browser-imports browser-import-assets browser-imports-check \
        browser-preview-assets browser-setup-imports rust-branch-coverage readme-gif readme-gif-check \
        cpu-isolation-check model-candidate-benchmark model-evidence-check sales-import preview-preflight preview-storage-check

help: ## Show implemented blueprint commands and future-runtime boundaries.
	@printf '%s\n' 'Implemented: bootstrap test validate docs-check lint check demo coverage package clean' \
	  'Preview checks: rust-check rust-coverage rust-branch-coverage rust-demo fixture-worker-check fixture-worker-coverage compose-preview-check ui-preview-check' \
	  'Launch the isolated sales preview in a browser: compose-browser-preview' \
	  'Run the bundled everyday workflow examples: demos or browser-demos' \
	  'Run browser-setup to review Linux prerequisites and get evaluation models' \
	  'Summarize a selected CSV or XLSX in one offline worker: sales-import' \
	  'Start the browser import preview on local Linux Docker: browser-imports' \
	  'Open model downloads and spreadsheet imports together: browser-setup-imports' \
	  'Check Chromium imports with the real offline Docker worker: browser-imports-check' \
	  'Check the local engine, resource limits and Compose plugin: preview-preflight' \
	  'Check browser API recovery on a full Linux filesystem: preview-storage-check' \
	  'Check CPU evaluation isolation and recovery: cpu-isolation-check' \
	  'Measure the pinned Linux CPU candidate: model-candidate-benchmark' \
	  'Run model-evidence-check to audit saved benchmark JSON from stdin' \
	  'Audit saved reports for both candidates and languages: python3 -m scripts.audit_sales_mapping --matrix REPORT ...' \
	  'Future implementation gates: runtime-check worker-check ui-check benchmark docker-check' \
	  'The Rust fixture driver runs the bundled sales demo. Product runtime gates remain separate.'

bootstrap: ## Install pinned blueprint validation dependencies into .venv (network required).
	python3 -m venv .venv
	.venv/bin/python -m pip install -r requirements-dev.txt

test: test-spec ## Run semantic and JSON Schema specification tests after bootstrap.

test-spec:
	"$(PYTHON)" scripts/run_tests.py

validate: ## Validate JSON Schemas, examples, links, and 90-story dependency graph.
	"$(PYTHON)" scripts/validate_blueprint.py

docs-check: validate ## Includes Markdown fences and local-link checks.

lint: ## Compile first-party Python source; product language linters are separate future gates.
	"$(PYTHON)" -m compileall -q tools scripts tests

check: lint test validate ## Verify this delivered blueprint only.

demo: ## Compute exact totals from included synthetic CSV; no model or email.
	"$(PYTHON)" scripts/demo.py

rust-demo: ## Run the deterministic sales fixture through the Rust driver.
	cargo run --quiet --locked -p oouu-core --bin sales_fixture -- "$$(command -v "$(PYTHON)")"

sales-import: ## Summarize one explicitly selected CSV or XLSX in a local Docker worker.
	@cargo build --quiet --locked -p oouu-core --bin sales_fixture --target-dir target
	@"$(PYTHON)" -m scripts.summarize_local_sales \
	  "$${OOUU_SALES_FORMAT:?Set OOUU_SALES_FORMAT to csv or xlsx}" \
	  "$${OOUU_SALES_INPUT:?Set OOUU_SALES_INPUT to the selected file}"

demos: ## Print the bundled everyday workflow reports as JSON.
	@cargo run --quiet --locked -p oouu-core --bin workflow_demo -- --all

coverage: ## Measure spec-harness lines/branches, separate from future framework coverage.
	"$(PYTHON)" -m coverage erase
	"$(PYTHON)" -m coverage run --branch --source=tools scripts/run_tests.py
	"$(PYTHON)" -m coverage report
	"$(PYTHON)" -m coverage json -o quality/coverage.json
	"$(PYTHON)" scripts/check_coverage.py

package: check ## Create consolidated Markdown guide and source ZIP in dist/.
	"$(PYTHON)" scripts/package_blueprint.py

runtime-check: rust-check worker-check ui-check ## Blocks until real components exist.

rust-check:
	@test -f Cargo.toml -a -f Cargo.lock || { printf '%s\n' 'BLOCKED: Rust runtime and lockfile are not implemented. See ROADMAP M0-M2.'; exit 2; }
	cargo fmt --all --check
	cargo clippy --workspace --all-targets -- -D warnings
	cargo test --workspace --locked

rust-coverage: ## Enforce Rust preview line coverage across unit and integration tests.
	cargo llvm-cov --workspace --locked --summary-only --fail-under-lines 95

rust-branch-coverage: ## Enforce line and branch coverage for each Rust crate.
	@set -e; \
	oouu_rust_coverage=$$(mktemp); \
	trap 'rm -- "$$oouu_rust_coverage"' 0; \
	cargo +nightly-2026-06-30 llvm-cov --workspace --locked --branch --summary-only --json --output-path "$$oouu_rust_coverage"; \
	"$(PYTHON)" scripts/check_coverage.py --rust-branches "$$oouu_rust_coverage"

fixture-worker-coverage: ## Enforce line and branch coverage for the Python worker and preview harnesses.
	@set -e; \
	oouu_coverage_dir=$$(mktemp -d); \
	trap 'rm -rf -- "$$oouu_coverage_dir"' 0; \
	export COVERAGE_FILE="$$oouu_coverage_dir/.coverage"; \
	export COVERAGE_RCFILE="$(CURDIR)/quality/coverage-fixture-worker.ini"; \
	"$(PYTHON)" -m coverage run -m unittest discover -s tests; \
	"$(PYTHON)" -m coverage combine; \
	"$(PYTHON)" -m coverage report; \
	"$(PYTHON)" -m coverage json -o "$$oouu_coverage_dir/report.json"; \
	"$(PYTHON)" scripts/check_coverage.py --fixture-worker "$$oouu_coverage_dir/report.json"

fixture-worker-check: ## Verify the synthetic worker and Rust workflow using Docker.
	cargo build --locked -p oouu-core --bin sales_fixture --target-dir target
	"$(PYTHON)" scripts/check_fixture_container.py target/debug/sales_fixture

compose-preview-check: ## Run the bundled offline fixture in a temporary Compose project.
	"$(PYTHON)" -m scripts.check_preview_compose

preview-preflight: ## Check offline Linux preview prerequisites before building images.
	@"$(PYTHON)" -m scripts.check_preview_compose --preflight compose

preview-storage-check: ## Exercise a full preview journal on a private Linux tmpfs.
	cargo build --locked --target-dir target --bin oouu-api
	"$(PYTHON)" -m scripts.check_preview_storage

browser-preview-assets: ## Build the Rust service and bundled TypeScript interface.
	cargo build --locked --target-dir target --bin oouu-api
	npm --prefix apps/ui run build

browser-demos: browser-preview-assets ## Open an authenticated browser session for the bundled demos.
	"$(PYTHON)" -m scripts.launch_preview --demos-only

browser-setup: browser-preview-assets ## Open setup checks and model downloads in the demo browser.
	"$(PYTHON)" -B -m scripts.launch_preview --setup

browser-import-assets: browser-preview-assets
	cargo build --locked --target-dir target --bin sales_fixture

browser-imports: browser-import-assets ## Open the paired preview with isolated spreadsheet imports.
	"$(PYTHON)" -m scripts.launch_preview --demos-only --imports

browser-setup-imports: browser-import-assets ## Open model setup and isolated spreadsheet imports together.
	"$(PYTHON)" -B -m scripts.launch_preview --setup --imports

browser-imports-check: browser-import-assets ## Check Chromium file selection through the offline Docker worker.
	OOUU_TEST_PYTHON="$$("$(PYTHON)" -c 'import sys; print(sys.executable)')" npm --prefix apps/ui run test:e2e:imports

readme-gif: browser-preview-assets ## Record the synthetic sales demo from the paired browser.
	node apps/ui/tests/readme-gif.mjs --write "$$(command -v "$(PYTHON)")"

readme-gif-check: browser-preview-assets ## Compare the README GIF with a fresh recording.
	node apps/ui/tests/readme-gif.mjs --check "$$(command -v "$(PYTHON)")"

compose-browser-preview: browser-preview-assets ## Run the offline sales fixture and enable bundled demos.
	"$(PYTHON)" -m scripts.launch_preview

ui-preview-check: ## Build and test the paired local browser interface with Chromium.
	cargo build --locked --target-dir target --bin oouu-api --bin sales_fixture
	npm --prefix apps/ui run build
	npm --prefix apps/ui test
	OOUU_TEST_PYTHON="$$("$(PYTHON)" -c 'import sys; print(sys.executable)')" npm --prefix apps/ui run test:e2e

worker-check:
	@test -f workers/pyproject.toml || { printf '%s\n' 'BLOCKED: production Python worker is not implemented.'; exit 2; }
	@printf '%s\n' 'BLOCKED: wire pinned worker lint/type/property/coverage commands after its dependency lock exists.'
	@exit 2

ui-check:
	@printf '%s\n' 'BLOCKED: production UI requires guided setup, task launch, and model selection. Use make ui-preview-check for the run review interface.'
	@exit 2

cpu-isolation-check: ## Verify CPU network isolation, completion lifetime, and workspace recovery on Linux.
	"$(PYTHON)" -m scripts.check_cpu_isolation

model-candidate-benchmark: ## Measure the pinned CPU candidate with off-device networking unavailable.
	@unshare --map-current-user --net "$(PYTHON)" -m scripts.benchmark_sales_mapping \
	  "$${OOUU_BACKEND_ARCHIVE:?Set OOUU_BACKEND_ARCHIVE to the pinned release archive}" \
	  "$${OOUU_MODEL_GGUF:?Set OOUU_MODEL_GGUF to the pinned model file}"

model-evidence-check: ## Audit a saved column-mapping benchmark supplied on stdin.
	@"$(PYTHON)" -B -m scripts.audit_sales_mapping

benchmark:
	@printf '%s\n' 'BLOCKED: full workflow and hardware-tier benchmarks are pending. Use make model-candidate-benchmark for the synthetic CPU candidate.'
	@exit 2

OOUU_PACKAGE_DIR ?= dist/oouu-docker

package-preview: ## Build an immutable local Docker Compose bundle.
	"$(PYTHON)" -B -m scripts.package_preview "$(OOUU_PACKAGE_DIR)" --export-images
	@printf 'Start oouu with %s/start-oouu\n' "$(OOUU_PACKAGE_DIR)"

package-preview-check: ## Verify a signed Docker bundle, browser and stopped-state recovery.
	@set -e; \
	oouu_test_package="$$(mktemp -d)"; \
	trap 'rm -rf -- "$$oouu_test_package"' 0; \
	"$(PYTHON)" -B -m scripts.package_preview "$$oouu_test_package/compose" --export-images; \
	ssh-keygen -q -t ed25519 -N '' -f "$$oouu_test_package/test-key"; \
	printf 'oouu-release %s\n' "$$(cat "$$oouu_test_package/test-key.pub")" > "$$oouu_test_package/test-signers"; \
	"$(PYTHON)" -B -m scripts.package_release "$$oouu_test_package/compose" "$$oouu_test_package/signed" \
	    --signing-key "$$oouu_test_package/test-key"; \
	deploy/install-oouu "$$oouu_test_package/test-signers" "$$oouu_test_package"/signed/*.tar.gz \
	    "$$oouu_test_package"/signed/*.tar.gz.sig "$$oouu_test_package/installed"; \
	"$(PYTHON)" -B -m scripts.check_packaged_preview "$$oouu_test_package/installed" --watch --models --recover

docker-check: package-preview-check ## Verify the local Docker preview.

clean: ## Delete reproducible packaging and Python caches only; never user/model data.
	"$(PYTHON)" -c 'from pathlib import Path; import shutil; shutil.rmtree("dist", ignore_errors=True); [shutil.rmtree(p, ignore_errors=True) for d in ("tools", "scripts", "tests") for p in Path(d).rglob("__pycache__")]'
