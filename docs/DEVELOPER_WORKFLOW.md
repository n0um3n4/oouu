# Developer workflow and Makefile contract

## What is implemented in this delivery

This package contains a dependency-free Python specification harness for workflow graph validation, metadata checks, hypothetical model-residency accounting, exact single-currency fixture arithmetic, canonical JSON fixture digests, and email state transitions. It also contains JSON Schemas, synthetic examples, tests, documentation validation, and reproducible packaging tooling.

The specification harness is deliberately small. It does not load models, authenticate users, sandbox workers, implement a durable scheduler, inspect real XLSX files, or submit email. An approval ancestor in a DAG is a useful lint, not proof of a valid content-bound authorization. A model manifest accepted as metadata is not a verified publisher, downloaded artifact, or licensing decision. Hypothetical MiB values exercise accounting logic only.

## Prerequisites and commands

Contributors need Python 3.12+ and GNU Make for blueprint work. End users of the proposed application will use packaged services and a launcher instead. The Makefile uses a local `.venv/bin/python` if one exists; otherwise it uses `python3`. Override `PYTHON` when needed.

| Command | Actual behavior now |
| --- | --- |
| `make help` | Show implemented commands and blocked product targets. |
| `make bootstrap` | Create `.venv` and install the pinned schema/coverage packages; requires package-registry access. |
| `make test` | Run semantic and JSON Schema tests with unittest and the pinned schema library; empty discovery fails. |
| `make validate` | Check JSON Schemas, example semantics, local links, code fences, backlog fields/dependencies, RFC/ADR counts. |
| `make lint` | Compile delivered Python for syntax. This is not the future Rust/Python-worker/TypeScript lint suite. |
| `make check` | Run syntax checks, tests, and blueprint validation. |
| `make demo` | Calculate the synthetic fixture's exact MXN total and record that no model/email ran. |
| `make coverage` | Measure lines and branches for `tools/spec_harness.py`, with separate thresholds. |
| `make fixture-worker-coverage` | Require 95% line and 90% branch coverage for each Python scope, including the synthetic worker, guided sales mapping, Docker check harness, and CPU candidate evaluation harness. |
| `make package` | Recheck, then write the consolidated guide and source ZIP. |
| `make clean` | Delete reproducible `dist` output and selected Python caches; preserve examples, reports, user/model directories. |
| `make rust-check` | Fail explicitly until Rust source and a lockfile exist; then run format, clippy, tests. |
| `make rust-coverage` | Require 95% line coverage across Rust unit and integration tests using `cargo-llvm-cov` 0.8.5 and the pinned Rust toolchain. |
| `make rust-branch-coverage` | Require 95% line and 90% branch coverage in each first-party Rust crate using unit and integration tests. |
| `make fixture-worker-check` | Build the Linux worker, verify the framed preview and CSV/XLSX summary contracts, and exercise Rust replay and XLSX validation through private sockets. |
| `make compose-preview-check` | Build the pinned preview images and check isolated execution and replay in a temporary project on a local Linux Docker Engine. |
| `make preview-preflight` | Check local Docker access, Linux worker resource controls and the Compose plugin. The selected-file launcher runs the engine checks before creating a worker. |
| `make compose-browser-preview` | Launch the loopback browser preview of a verified offline Compose fixture. |
| `make browser-setup-imports` | Start one paired session with Linux setup, model downloads, and isolated Docker spreadsheet imports. |
| `make ui-preview-check` | Compile the browser assets and enforce 90% line and branch coverage for the contract unit suite and Chromium application suite. |
| `make worker-check`, `make ui-check` | Report missing production worker and consumer UI capabilities. |
| `make cpu-isolation-check` | Verify that a synthetic CPU completion enters a private Linux network namespace as the current user, inherits its workspace lease, and exits when its evaluator is killed. Verify that the next evaluation reclaims the abandoned workspace. |
| `make model-candidate-benchmark` | Measure the pinned synthetic Linux CPU candidate in a fresh network namespace. Supply both pinned public asset paths. Set `OOUU_MODEL_EVAL_LANGUAGE=es` for Spanish cases and `OOUU_MODEL_HELD_OUT_PASSES` to 2 or 3 for repeated trials. |
| `make benchmark`, `make docker-check` | Report pending full workflow and hardware-tier benchmarks or the release Compose stack. |
| `make sales-import` | Summarize a selected local CSV or XLSX in a single-use offline worker on Linux. Set `OOUU_SALES_INPUT` and `OOUU_SALES_FORMAT`. |

`requirements-dev.txt` pins the directly used Python tools. A future product release must additionally produce reviewed transitive dependency locks and integrity information for all build/runtime environments. The blueprint's direct pins are not represented as a completed supply-chain lock.

To reproduce the Qwen3 column-mapping comparison, set
`OOUU_MODEL_CANDIDATE=qwen3-1.7b-q4-k-m-comparison` when running
`make model-candidate-benchmark`. Supply the GGUF from the [pinned comparison
manifest](../models/evaluation/qwen3-1.7b-q4-k-m-comparison.json) and the same
llama.cpp archive as for the catalog candidates. Set
`OOUU_MODEL_HELD_OUT_PASSES=3` and run once with each of
`OOUU_MODEL_EVAL_LANGUAGE=en` and `OOUU_MODEL_EVAL_LANGUAGE=es`. The benchmark
verifies both local files and records each trial. Pipe one saved report into
`make model-evidence-check` to check the recorded identity and grades.

Run `python3 -m scripts.evaluate_sales_mapping BACKEND GGUF --guarded` with
`--candidate`, `--language`, and `--held-out-passes` to test the header check
with the same pinned assets and corpus. The evaluator runs completions in a
private network namespace. The report records which cases reached the model
and which produced a checked suggestion.

Install the Rust measurement tool with `cargo install cargo-llvm-cov --version 0.8.5 --locked`. The preview's stable Rust toolchain measures lines and regions. For branch instrumentation, install `rustup toolchain install nightly-2026-06-30 --profile minimal --component llvm-tools`. The browser check measures the emitted contract module with Node and the emitted application module with Chromium. The supported-browser matrix remains release work.

## Verify the browser demo and Docker bundle

Use **make readme-gif** after changing application logic or the interface. Run **make readme-gif-check** to reconstruct the same walkthrough from synthetic files. The image records the exact source fingerprint and the check compares the visible frames.

Run **make package-preview-check** to sign the pinned Linux bundle with a
disposable key and verify its installation. The check starts a disposable
Compose project, verifies a spreadsheet import and a repeat from a read-only
folder, and reopens the completed work after restart and backup recovery.
Run **make package-preview** to keep a local bundle.

## Review model benchmark evidence

Audit the four bundled Linux CPU reports against the pinned inputs and recompute each held-out grade.

```sh
python3 -m scripts.audit_sales_mapping --matrix quality/model-eval/*.json
```

## Back up preview history

Stop the preview, choose an existing backup folder, and run the commands below. Substitute the path to your saved state directory for `$HOME/oouu-history`. The copy command verifies the journal and referenced reports and prints the new backup path.

```sh
cargo build --locked -p oouu-core --bin sales_fixture
target/debug/sales_fixture copy-state "$HOME/oouu-history" /path/to/backups
```

To recover, run the same copy command with the verified backup as its input and a separate existing destination folder. Pass the new path printed by the command to the launcher using `--state-dir`. Open **Repeat** to resume saved schedules and reconnect any watched folder after recovery.

## Planned repository layout

| Future path | Responsibility | First implementation milestone |
| --- | --- | --- |
| `crates/contracts` | Versioned types, errors, artifact references | M0 |
| `crates/core` | Workflow compiler, scheduler, event/state ownership | M1–M2 |
| `crates/policy` | Capabilities, approvals, resource admission | M1–M4 |
| `crates/inference` | Model catalog, local adapters, role-profile selection | M1–M3 |
| `crates/inference-supervisor` | Bounded child-engine lifecycle, leases and cancellation | M1–M3 |
| `crates/api` | Authenticated local HTTP/UI service and progress | M1–M3 |
| `crates/mail` | Frozen outbox, TLS submission, UNKNOWN reconciliation | M4 |
| `workers/data` | Restricted deterministic spreadsheet/table tools | M1–M4 |
| `apps/ui` | TypeScript task templates and workflow editor | M2–M3 |
| `launcher` | Thin platform preflight/setup/session helper | M2–M3 |
| `evals` | Versioned task datasets and local-model eval runners | Starts M0, expands continuously |
| `benchmarks` | Named hardware, model/profile and whole-workflow measurements | Starts M0 |
| `deploy` | Qualified images, Compose profiles, upgrade/install scripts | M2–M5 |

Do not create empty placeholder modules merely to make build commands pass. Replace the blocked Makefile targets with real reproducible checks as each component lands. Keep unavailable platforms and optional GPU lanes visible in release evidence.

## CI lanes to implement

1. Fast deterministic lane: formatting, schema compatibility, static types, unit/property tests, artifact integrity, and documentation links.
2. Integration lane: real SQLite and temporary artifacts, process boundaries, fake model/SMTP services, crash/restart, and resource limits.
3. Browser lane: consumer flows, accessibility, hostile-origin tests, content-bound approval, cancellation, and history.
4. Live-model lane: pinned model/engine/template/configuration tuples with synthetic or explicitly authorized test data.
5. Hardware/release lane: named physical laptops plus OS installation, upgrade/rollback, offline boundary, low-memory, battery/thermal behavior, and connector conformance.

Pin CI actions and release base images to reviewed immutable revisions. Run untrusted pull requests without release credentials or access to private data. A live-model evaluation should not be required for every documentation edit; run affected gates based on the changed risk. Release-critical gates must still have current evidence.

## First working slice

Implement one CSV import, one model-driven column-mapping role, one exact calculation, one deterministic verifier, and one drafting role. Run the roles against both a shared model and a serial specialist plan. Persist the steps and prove restart behavior. Add real XLSX and external mail only after the relevant contracts and failure gates exist.

Keep a separate record of measured results and proposed targets. The accompanying [validation report](../quality/VALIDATION_REPORT.md) reports only work actually executed for this blueprint.
