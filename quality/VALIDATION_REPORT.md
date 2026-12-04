# Validation report

## Local browser developer preview

| Check | Observed result |
| --- | --- |
| `make rust-check` | 66 tests passed. Formatting and Clippy checks passed. |
| `make rust-coverage` | 96.78% line coverage across the Rust workspace. The API modules range from 95.24% to 100% line coverage. |
| `make fixture-worker-coverage` | 165 Python tests passed. The synthetic worker measured 100% line and branch coverage. The Docker fixture harness measured 99.56% lines and 98.15% branches. |
| `make fixture-worker-check` | The isolated worker matched exact CSV and XLSX results, rejected cached formulas, and passed the isolation probe. Rust verified the XLSX evidence and replayed the sales draft through the private socket workflow. |
| `make ui-preview-check` | Contract unit tests measured 100% lines and branches. Chromium measured 95.78% of application lines and 94.44% of application branches. |
| `make compose-browser-preview` | On Linux x86-64 with Docker Engine 28.5.2 and Compose 5.1.3, both services ran with networking disabled. A fresh core container replayed the result. Chromium displayed the verified MXN 10.00 total and draft after the Compose project shut down. |
| Git review policy | Eight unit and end-to-end tests passed with 100% line and branch coverage. |
| Source packaging | The archive passed integrity checks and contained the UI sources, lockfile, and launcher. |

Chromium paired with the loopback service, displayed the exact synthetic MXN total and unsent draft, showed an error when Rust rejected an altered artifact, and requested cancellation of a stalled fixture worker. The browser returned to pairing when its stored token was rejected. Rust unit tests exercise pairing and session expiry. The pairing and review screens passed automated accessibility checks, including the review screen at a narrow viewport.

Rust coverage uses the pinned stable compiler's line and region instrumentation. Production worker scheduling, supported-platform and browser qualification, guided task and model onboarding, signed distribution, and the real-user pilot remain production release gates. [Release roadmap](../docs/ROADMAP.md)

## Initial blueprint baseline

**Date:** 2026-12-03. **Status:** delivered blueprint checks passed.

### Scope

Only the delivered documents, schemas, synthetic examples, and Python specification harness were verified. No production Rust framework, browser UI, Docker service, local model, XLSX engine, or real email connector has been implemented or tested in this package. Results below must not be represented as framework coverage, model quality, or production-readiness evidence.

### Executed checks

| Check | Observed result |
| --- | --- |
| Clean local bootstrap | `make bootstrap` created a virtual environment and installed the pinned direct development requirements successfully. |
| Python syntax | `make lint` passed for tools, scripts, and tests. |
| Specification tests | 92 unittest methods passed, zero failures, zero errors, zero skipped tests; parameterized cases include 245 deterministic Decimal-oracle datasets. |
| Harness statement coverage | 213 of 213 executable statements in `tools/spec_harness.py`: **100%**. |
| Harness branch coverage | 124 of 124 measured branches in that file: **100%**, zero partial branches. |
| JSON Schema / examples | Three Draft 2020-12 schemas validated and four example documents passed their assigned schemas and semantic checks. |
| Workflow examples | Valid topological order; strict-offline draft has no external connector; email example requires static approval ancestry. |
| Model fixture | Synthetic manifest rejected by the production-mode metadata admission check. No actual model was installed. |
| Residency fixture | Hypothetical serial peaks of 3,584 / 5,632 / 3,328 MiB were calculated as expected. These are arithmetic fixtures, not measured model memory. |
| Exact calculation demo | Four synthetic MXN amounts summed exactly to `10.00`; output explicitly records no inference and no email. |
| Planning structure | 18 epics, 90 stories, 226 dependency edges, 8 RFCs, and 14 ADRs checked. No unresolved story dependencies or cycles. |
| Documentation | Markdown fences and local links checked; current counts are in the machine-readable blueprint report. |
| Future-product targets | Rust, worker, UI, model benchmark, and Docker checks each returned the expected blocked exit status instead of a false success. |

Measurement environment: Linux execution environment, Python 3.12.16, coverage.py 7.18.0, and jsonschema 4.26.0. The final commands were rerun using the new project virtual environment. Rust/cargo and Docker were not available; no runtime code or release images exist to test with them in this blueprint.

### Evidence

- [Test results](test-results.json)
- [Coverage summary with denominators](coverage-summary.json)
- [Detailed coverage data](coverage.json)
- [Blueprint/schema/link/backlog checks](blueprint-checks.json)
- [Synthetic calculation output](demo-result.json)
- [Future-target failure checks](future-target-checks.json)
- [Test source](../tests/test_spec_harness.py)

### Important limitations

The harness validates a small contract subset. A valid DAG approval ancestor does not authenticate a person or bind a live MIME message. A metadata record does not prove artifact provenance or license compliance. A memory sum does not measure a real model or guarantee allocator behavior. The state-transition tests do not implement SMTP, TLS, recipient acceptance, or durable storage. The exact-money function processes canonical strings from one declared currency; it is not a general spreadsheet engine.

No model evaluations, GPU/CPU benchmarks, Docker isolation tests, hardware qualification, browser accessibility tests, live XLSX recalculation, real-email submission, mutation tests, or penetration tests were executed. Those remain explicit roadmap gates. The proposed future-component coverage thresholds are documented separately in [the test strategy](../docs/engineering/TEST_STRATEGY.md).

The source archive is generated with a file inventory and SHA-256 digests, omits environments/caches/model weights and private-data directories, and is checked for ZIP integrity during packaging. Rebuilding uses the same source checks; distribution remains an engineering blueprint rather than an installable consumer application.
