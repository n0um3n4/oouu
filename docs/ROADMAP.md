# Delivery roadmap: local agent workflows

The repository includes a runnable developer preview and the engineering plan for the consumer release. The milestone conditions below remain open. The validation report records measured results and their scope. [Preview validation](../quality/VALIDATION_REPORT.md)

## 1. Product outcome

A person with an ordinary laptop starts a guided Docker-based application with a local browser interface, learns which local models their machine can support, deliberately downloads one, chooses local folders, and runs a reusable workflow. In the first complete example, specialized agents find an appropriate spreadsheet, inspect its structure, request deterministic calculations, verify the resulting report, and prepare an email. A separately authorized delivery step sends the approved content once the external-delivery gate is met. The M3 consumer MVP stops at a draft or controlled local mail sink; actual off-device email starts no earlier than M4. Model inference and private working artifacts remain on the user's machine.

This is a local-first application with explicitly connected actions. Offline inference and calculations work after installation and model acquisition. Downloading a model or sending an email requires the corresponding network capability. The product must never silently route a failed local inference request to a hosted model.

The architecture uses a Rust control plane, a separately managed llama.cpp inference process, constrained Python data workers, a local SQLite control database, and content-addressed artifacts. Consumer usability requires a simple browser interface on loopback plus guided setup; a CLI remains useful for developers and automation. Docker Compose is the primary packaging route. Docker installation, virtualization, disk sharing, and available VM memory remain visible prerequisites. Containerized CPU inference is the portable baseline; optional host-native inference can provide platform-specific acceleration after capability testing. See [architecture](ARCHITECTURE.md), [product requirements](PRODUCT_REQUIREMENTS.md), [model strategy](MODEL_STRATEGY.md), and [protocols](PROTOCOLS.md).

## 2. Audience and provisional hardware tiers

The baseline user is not expected to own a GPU, understand model quantization, use a terminal, or configure Python. Hardware tiers are product hypotheses to be measured, not estimates of population prevalence:

| Tier | Product intent | Default behavior |
| --- | --- | --- |
| 8 GB installed RAM | Constrained support where a validated model and workload fit | One resident model at a time, one inference request at a time, conservative context/data limits, and explicit refusal when the effective budget is insufficient. Different role models may run serially with measured cold-swap costs. |
| 16 GB installed RAM | Primary general-laptop target | A bounded model pool with qualified per-role choices and moderate tabular workflows; serial execution remains the default unless measured overlap fits. |
| 32 GB or more | Enhanced profile | Larger validated workloads or multiple resident role models when aggregate weights, KV/context, workers, and headroom fit; concurrency increases only after measurement. |

Admission uses available memory, backend overhead, context/KV memory, worker reservations, Docker/container limits, VM memory allocations, and operating-system headroom. The usable budget is bounded by the narrowest limit; an 8 GB laptop may be unable to support the Docker-based model profile after these reservations. Installed RAM alone does not prove that a particular model will run. CPU inference is a supported baseline; a discrete GPU or NPU is not required. A hardware probe does not upload identifiers or diagnostics by default. See [hardware and audience research](HARDWARE_AND_AUDIENCE.md).

Cross-platform is a product goal, not a claim that one container test certifies every host. Release on an explicitly named, certified host/backend mode first if necessary. Broader v1 distribution requires separate Windows x86-64, macOS ARM64, and Linux x86-64 Docker setup, mount/permission, isolation, recovery, and resource tests. GPU support must be verified per host and backend; do not assume that a Linux container on macOS can use Metal. Additional architectures and OS versions must be listed as experimental until their release matrix passes.

## 3. Scope boundaries

### Developer preview

A developer can exercise an offline workflow using a real, pinned local model and small known fixtures. The preview establishes protocol behavior, deterministic calculations, basic file boundaries, traceability, and explicit failure states. It is not distributed as an ordinary-user production application.

### Consumer MVP

An invited ordinary user can complete guided Docker setup, open a local browser interface, complete hardware/model onboarding, choose explicitly configured shared folders or import files, and run a narrow spreadsheet-to-report-to-email workflow without day-to-day command-line work. Browser file import does not automatically grant a container arbitrary access to host paths. A guided launcher or setup flow configures allowlisted mounts without granting the application access to the Docker socket. The supported spreadsheet contract is CSV and explicitly supported XLSX value-reading/writing operations. Unknown or stale formula results are not silently accepted, macros are not executed, and arbitrary generated Python or shell code is excluded.

The M3 consumer MVP may certify one host/backend mode and a controlled local test sink; it does not send real external email. The qualified external email connector follows at M4 after its uncertainty, recipient-acceptance, TLS, and authorization gates pass. Users can choose a template and connect typed steps in a simple visual workflow editor; advanced runtime settings stay in a separate view. The system recommends a qualified model profile for each agent role and an overall residency/scheduling plan based on task requirements and effective resources. It explains download/storage size, peak memory estimates, measured quality, and expected cold swaps; the user confirms downloads and can choose compatible alternatives. Agents may use different small models, and roles using the same model artifact can share its process. The MVP graph is static and typed, with bounded agent loops; runtime expansion of the task graph is deferred. Every unsupported platform, format, formula feature, model profile, or email provider is visibly identified. At M3 the interface prepares and reviews drafts or submits synthetic messages to a controlled local test sink. From M4, real sending remains draft-first and requires the applicable authorization policy. Remembered policies may authorize bounded repeat workflows, but a change to recipients, attachments, data scope, or action outside that policy requires renewed review.

### Verified v1

The supported platform matrix passes, model profiles have measured suitability reports, durable recovery and unknown email outcomes are handled correctly, resource limits are enforced, meaningful coverage gates pass, and a real-user pilot has produced evidence about usefulness and failures. Distribution includes pinned images and artifacts, tested updates, recovery, accessible onboarding, diagnostics, and a support procedure. Container isolation is one layer of the security design; it does not itself authorize host-file access or make arbitrary agent-generated code safe.

### Later scope

Potential later work includes additional connectors, richer spreadsheet recalculation through an isolated engine, optional local embedding search, advanced visual workflow editing, additional model backends, enterprise controls, and remote multi-device execution. Each requires a separate RFC and acceptance criteria. Remote execution would change the initial local-only trust model and must never be introduced through an implicit fallback.

## 4. Milestones, dependencies, and effort envelopes

All effort figures are initial planning estimates in focused engineer-weeks, including implementation and its direct verification. They are not calendar commitments, staffing guarantees, or estimates derived from measured project velocity. Security review, model behavior, platform isolation, Docker/virtualization setup requirements, and real-user recruitment are major unknowns. Update the forecast after M1 using actual delivery and failure data.

| Milestone | Incremental planning effort | Cumulative base effort | Deliverable and exit condition |
| --- | --- | --- | --- |
| M0 — Contracts and feasibility | 2–3 | 2–3 | Freeze the first workflow contract, identify actual target machines, validate candidate model/tool behavior, and record resource and security assumptions. |
| M1 — Offline developer vertical slice | 3–6 | 5–9 | Pinned local model plus file discovery, deterministic fixture calculations, evidence-backed report, draft email, and end-to-end tracing. No hidden cloud traffic. |
| M2 — Durable execution and data correctness | 4–7 | 9–16 | Persistent run/step state, cancellation, bounded loops, leases, recovery, safe file/artifact handling, and supported spreadsheet semantics pass fault tests. |
| M3 — Consumer MVP | 3–5 | 12–21 | A certified Compose stack and guided browser interface provide onboarding, templates, model recommendations, report/draft previews, and review flows to invited users. Email is draft-only or a controlled local test sink; real off-device sending is excluded. |
| M4 — Resource and platform hardening | 5–8 | 17–29 | Resource admission, low-memory behavior, sandbox isolation, and the intended platform modes are tested on real machines. Actual external email is first eligible after UNKNOWN-outcome, all-recipient acceptance, verified-TLS, and authorization gates pass. |
| M5 — Quality and release assurance | 6–9 | 23–38 | Coverage, adversarial evaluation, update/recovery, signed/pinned distribution artifacts, dependency review, performance reporting, and operational procedures meet release gates. |
| M6 — Pilot and v1 decision | 5–7 | 28–45 | Observe actual use, repair failures, rerun regressions, publish limitations and measured results, and explicitly accept or reject v1 release readiness. |

Reserve approximately 30% for unknowns and remediation: roughly 36–59 engineer-weeks for the full scoped v1 envelope. Scope reductions and reuse can change this substantially. Parallel staffing can shorten elapsed time but does not divide it linearly; several gates depend on platform testing, trustworthy evaluation data, and user feedback. Pilot elapsed time also depends on access to willing users and appropriate real tasks.

The numbers are not an instruction to spend all of that time before learning. M1 is the earliest major decision point: if the model, hardware, or product premise fails, revise scope before building the rest.

```mermaid
flowchart TD
    M0["M0: Contracts and feasibility"] --> M1["M1: Offline vertical slice"]
    M1 --> M2["M2: Durability and correctness"]
    M2 --> M3["M3: Consumer MVP"]
    M3 --> M4["M4: Platform and resource hardening"]
    M3 --> E["Ongoing user feedback and evaluations"]
    M4 --> M5["M5: Release assurance"]
    E --> M5
    M5 --> M6["M6: Pilot and v1 decision"]
```

Evaluation, security, and testing begin at M0. Their later milestones mean completed assurance work, not permission to defer basic controls.

The deterministic Rust sales demo runs the synthetic CSV-to-draft workflow and records results, tool attempts, and recovery outcomes. The [Linux CPU smoke result](../quality/linux-cpu-smoke.json) establishes that the pinned evaluation candidate can generate a synthetic completion. The [guided offline fixture](../quality/linux-guided-sales-smoke.json) exercises a real model proposal followed by operator confirmation. The M1 exit still requires task and platform qualification for production model use. Separate [offline smoke checks](../quality/linux-offline-smoke.json) passed in a Linux network namespace with only loopback. The production worker, UI, and Compose stack remain open release gates.

The first constrained sales-mapping evaluation scored 13 of 20, including 5 of 8 held-out cases. The offline candidate benchmark reproduced those counts in 34.9 seconds on the tested host, with a per-child peak of 614,348 KiB. The candidate remains unqualified. The deterministic fixture workflow is the verified calculation path. [Candidate benchmark](../quality/linux-model-candidate-benchmark.json)

The pinned 1.5B reference candidate reproduced 17 of 20 correct, including 7 of 8 held-out cases, under the same corpus and CPU settings. The benchmark command records the candidate identity, elapsed time, per-child peak RSS, and errors by case. Both models remain evaluation candidates. [Reference benchmark](../quality/linux-model-reference-benchmark.json)

The benchmark can repeat the held-out cases with the same pinned artifacts, prompts, and grammars. It records a digest of the exact inputs and identifies cases whose graded results vary across passes. [Preview validation](../quality/VALIDATION_REPORT.md)

The separate Spanish column-mapping corpus covers 20 synthetic cases. The 0.5B and 1.5B profiles scored 2 and 5 of 8 held-out cases on both passes. Each profile selected a column on all three held-out cases that required abstention. [Preview validation](../quality/VALIDATION_REPORT.md)

The guided sales fixture shows candidate proposals backed by a unique header match and requires the operator to confirm the amount column. The benchmark measures the same check for order ID, currency, and sale amount separately from raw model scores. [Preview validation](../quality/VALIDATION_REPORT.md)

The offline benchmark audit checks saved records against pinned inputs and recalculates each held-out grade. It reports guesses on cases that require abstention and identifies missing pins in historical evidence. [Model evidence check](DEVELOPER_WORKFLOW.md#review-model-benchmark-evidence)

The four current Linux CPU reports cover both pinned candidates in English and Spanish with three held-out passes per candidate and language. The matrix audit verifies all four records. Both candidates repeatedly selected columns where the cases required abstention and remain evaluation candidates. [Recorded CPU matrix](../quality/VALIDATION_REPORT.md#pinned-linux-cpu-evaluations)

The Linux CPU evaluation records byte limits for completion text and diagnostics and stops the completion process group if a stream exceeds its limit or the deadline expires. The evaluator loads private copies of the archive and model after verifying their sizes and digests. Each completion enters a fresh network namespace, including when launched by the direct evaluation and guided demo commands. A running backend exits if its evaluator dies. The next evaluation using the same temporary location reclaims abandoned managed workspaces and preserves those with active leases. [Preview validation](../quality/VALIDATION_REPORT.md)

The [Linux fixture worker container check](../quality/linux-worker-container-smoke.json) verified the reviewed preview and exact summary of a second synthetic CSV. The container ran with a read-only root, loopback-only networking, a non-root UID, and zero effective capabilities. Rust published and replayed a journaled preview with the worker limited to a single read-only socket directory.

The Linux launcher checks Docker's reported memory capacity before provisioning and samples available memory inside the engine. Imports, Compose, and replay share reservations per Linux account and Docker engine. A competing browser session deferred its import while an abandoned worker held its reservation, then retried successfully after recovery removed that worker. A disposable 32 MiB test confirmed a Docker memory-limit termination. Model-pool admission, production worker scheduling, and full deployment qualification remain open. [Preview validation](../quality/VALIDATION_REPORT.md)

The CLI and paired browser summarize selected CSV and value-only XLSX files through single-use offline workers. A CSV may use recognized English or Spanish headings and any column order. Rust checks the snapshot digest and coordinates. For a live CSV it also verifies the headings and recomputes the exact total from the source rows before the result can be saved or displayed. The browser shows the original headings for a mapped CSV. Completed imports offer a downloadable plain-text report with the calculation contract and source coordinates. Chromium exercised the real Linux Docker workers and confirmed rejection of a CSV with ambiguous headings and a workbook with cached formulas. Broader spreadsheet operations remain open. [Spreadsheet preview](../README.md#import-a-sales-file)

Completed browser imports also offer an email draft with a fixed subject and the verified report as its body. The user can review and download the draft as text and choose a recipient in their email application. A retained receipt can reopen the draft after restart. [Draft demo](../README.md#import-a-sales-file)

The Linux import launcher records ownership of its single worker in a private state directory. A crash test killed the launcher after the worker started, confirmed the paired service closed, then reopened the same state directory and verified Docker removed the abandoned container. After pairing, Chromium displayed the interrupted receipt. A second restart reopened the mapped CSV total, source digest, and original headings after the selected file had been removed. [Preview validation](../quality/VALIDATION_REPORT.md)

When storage fills during retained imports, the preview preserves the previous receipt if admission fails. If an accepted import cannot save its verified result, the browser explains the delay and the service saves the result in the same session after space becomes available. Tests exercised both writes on a bounded Linux filesystem with synthetic data. [Preview validation](../quality/VALIDATION_REPORT.md)

Seven everyday examples use typed read, verify and present stages to produce reports with input provenance. They run from the command line and from the paired browser preview. The browser journals bounded requests, accepts a retry under the original request ID, and verifies saved output before replay. Chromium exercised all examples and reopened their history after a restart. These checks cover bundled synthetic data. [Everyday workflow demos](../README.md#everyday-workflow-demos)

The recorded sales fixture and bundled-demo dispatcher durably claim workflow leases with generation and deadline checks on step and run commits. Fault tests rejected late results, preserved accepted cancellations, and confirmed expiry stops a stalled worker wait. After process termination, recovery retired the abandoned lease, preserved finished attempts, and dispatched the next queued demo. [Journal decision](adrs/ADR-004.md) · [Preview validation](../quality/VALIDATION_REPORT.md)

Run history offers an explicit retry for interrupted bundled demos whose workflow and inputs still match. The retry queues one linked follow-up and preserves the original attempts. Chromium recovered the accepted follow-up after a lost response and reopened its verified preview and parent link from restored state. General retry classification and policy remain part of durable execution. [Preview validation](../quality/VALIDATION_REPORT.md)

When storage fills, the browser keeps the refused demo's request key for retry. An accepted demo with an uncommitted result pauses the dispatcher and leaves earlier reports readable. A Linux check verified both failure points, recovery without restarting, and one linked retry of the interrupted run. Chromium verified the refusal and pause messages. [Preview validation](../quality/VALIDATION_REPORT.md)

State copies preserve the committed SQLite journal and the content-addressed reports required for replay. A restored directory can launch a fresh paired session. The tests verified committed WAL state, refused a damaged report, and reopened the restored demo history in Chromium.

The Linux preview launcher can check host prerequisites before building assets. It tests a disposable SQLite WAL commit, reports available space on the selected state filesystem, checks loopback access, and checks Docker prerequisites for the requested mode. The preflight reported how to recover when the bounded test filesystem filled. [Preview validation](../quality/VALIDATION_REPORT.md)

The paired Linux setup view shows the storage check and Docker prerequisites for spreadsheet imports. It displays the launcher's remediation when a check is blocked and keeps the bundled demos available. [Setup demo](../README.md#local-browser-preview)

The setup view recommends a pinned CPU evaluation model using the preview process's memory and model-storage estimates. It shows exact file sizes and license IDs and offers user-initiated downloads with pause, resume, and verification. A Linux browser session can show setup alongside isolated Docker spreadsheet imports. Candidate qualification remains an independent release gate. [Model strategy](MODEL_STRATEGY.md) · [Preview validation](../quality/VALIDATION_REPORT.md)

Before an invited Linux x86-64 CPU pilot, qualify a model on a reviewed task corpus and verify production model and data worker scheduling, cancellation, recovery and resource admission. The pilot also needs guided setup, accessibility and backup recovery on a clean supported host. Signed distribution, upgrade and rollback evidence, additional platform qualification and observed pilot use remain release work.

The [Linux Compose fixture check](../quality/linux-compose-preview-smoke.json) ran that workflow in two offline containers and verified replay from a fresh Rust container. The paired developer browser shows saved totals, evidence, and draft emails. It requests durable cancellation for active runs. On Linux, the [preview command](DEVELOPER_WORKFLOW.md#prerequisites-and-commands) serves the verified Compose result from a temporary journal. Guided setup, task launch, and the inference supervisor remain consumer release gates.

The Linux x86-64 Docker preview now has a single launcher for its packaged
images. It runs the static `.oouu` editor, saved tasks and templates, calendar
repeats, run history, and the explicitly connected watched folder. A separate
opt-in service downloads pinned evaluation models. The default task execution
uses checked, deterministic steps. [Using oouu](../README.md)

Both pinned model candidates guessed on missing or ambiguous evidence in each
held-out repeat. Building a verified workflow with two local AI roles requires
passing the bilingual role and full-workflow evaluations. Clean-host
installation, update and rollback evidence still controls production
distribution. [Model evidence](../quality/model-eval)

## 5. Workstream sequencing

### Build a complete thin workflow first

The first slice uses a static typed graph, a local synthetic workbook with known results and a small directory of distractor files. A configured workflow selects the file, requests an approved calculation, validates the results, prepares a report, and drafts an email to a test recipient. Repeated execution produces equivalent supported calculations and an auditable artifact chain. A fake inference backend is useful for deterministic tests but does not count as validating local-model behavior. A local mail sink is useful for integration tests but does not prove external delivery.

### Keep authority outside agents

Workflow nodes may contain bounded model-driven investigation. The graph, capability policy, budgets, approval records, and side-effect executor remain explicit application concepts. Agent names do not grant credentials. Subagents receive only task-scoped data and capabilities. Document workers receive task-specific materialized inbox/outbox slots, never a mount of the complete artifact store; the trusted runtime validates and publishes their outputs. A model-generated assertion that an action was approved has no authorization value.

### Separate role models from simultaneous residency

A finder, analyst, verifier, and writer may each use a different qualified small-model profile. Their durable task contracts and artifact exchanges establish collaboration. A central model pool manages acquisition, reference sharing, admission, active-use pinning, eviction, and scheduling. A pre-provisioned Rust inference supervisor exposes a narrow authenticated load/probe/acquire/release/unload/cancel API using qualified profile identifiers; callers cannot supply arbitrary executable paths, arguments, or Docker-engine commands. On constrained laptops, role models run serially and idle models may be unloaded before the next is loaded; no active model is evicted. Identical artifacts can share one process. More capable machines may keep multiple models resident only when their combined weights, per-session KV/context memory, workers, Docker/VM limits, and headroom fit.

Benchmark the complete task against a shared-model baseline: smaller specialized models can incur cold-load and repeated-context costs, and task decomposition adds handoff overhead. More roles and more models are not automatically faster or more accurate. Runtime graph expansion is later work; the MVP uses explicit typed nodes and bounded loops inside them. Ordered fallback model profiles are compiled into the run identity before execution, and each attempt records its actual selection. Escalation outside that set requires an explicitly revised authorized plan.

### Advance spreadsheet support through explicit contracts

Start with values, typed columns, filtered rows, sums, counts, grouped aggregates, and exact supported decimal calculations. Version the operation schemas and preserve provenance. Add XLSX formula recalculation only after an RFC specifies supported semantics, caching/freshness rules, sandboxing, engine licensing, and a conformance corpus. Do not represent an arbitrary spreadsheet reader as a general Excel calculation engine.

### Make external effects a separate release gate

File writes occur in a managed output area with safe replacement and visible provenance. Emails use a durable outbox. Distinguish queued, authorized, submitting, accepted-by-provider, failed-before-submission, and unknown outcomes. Provider acceptance does not establish recipient delivery. An authorization belongs to a stable logical send operation: known-safe failures before submission can retry under the same scope and operation identity. A timeout after possible acceptance must not cause an automatic duplicate resend. Reconciliation or an informed manual decision is required. The first external connector sends message data only after every envelope recipient has been accepted; otherwise it aborts the transaction and reports the rejected recipients. Off-device submission requires certificate-verified TLS with no plaintext downgrade. Plaintext local sinks are isolated test-only configurations.

## 6. Release gate ownership

Every gate has a named owner, a reproducible test or review, a supported environment, a stored result, and an explicit status. The owner may be the same engineer in a small project; the responsibility must still be visible. An unrun gate is not a pass.

| Gate group | Minimum evidence before the applicable release |
| --- | --- |
| Functionality | The declared first workflow succeeds on the supported fixtures and fails clearly on unsupported inputs. |
| Correctness | Exact supported arithmetic and artifact provenance checks; no unsupported formula values silently treated as fresh. |
| Locality | Off-device-egress-denied integration runs succeed after setup while required local IPC/Compose traffic remains available; external connector traffic is limited to the declared operation. |
| Authority | Negative permission tests, path/symlink adversarial cases, task-slot isolation from unrelated artifacts, approval binding, and connector scope checks. |
| Durability | Process termination, duplicate events, disk-full, restart, and ambiguous external effects have tested outcomes. |
| Hardware | Actual 8/16/32 GB tier measurements where claimed; memory budgets and overload refusal; no GPU assumption. |
| Quality | Coverage and regression gates pass with scope and exclusions disclosed; model behavior evaluations remain separate. |
| Distribution | Docker prerequisite/setup, loopback-only exposure, image/artifact verification, update, interrupted update, rollback/recovery, uninstall, and data-preservation checks for every advertised host/backend mode. |
| Usability | A non-developer can complete the initial workflow, understand its permissions, inspect its results, and recover from expected errors. |
| Operations | Opt-in diagnostics, local deletion/export, documented limitations, release notes, incident handling, and support triage. |

The detailed gate definitions and story mapping are in [the acceptance matrix](ACCEPTANCE_MATRIX.md). The implementation backlog is in [the backlog](BACKLOG.md).

## 7. Test and evaluation policy

First-party coverage targets are 95% lines and 90% branches for Rust core where reliable branch instrumentation is available, 95% lines and 90% branches for Python workers, and 90% lines and branches for the TypeScript browser interface. Enumerated critical security and side-effect invariants require all specified scenarios to pass, regardless of aggregate coverage. Coverage is reported by component so UI or trivial utilities cannot hide uncovered policy code.

A changed-core mutation score of at least 80% is the initial target, first advisory while operators and exclusions are calibrated, then a blocking gate for stable critical modules. Equivalent mutants and exclusions require written justification. Do not increase the score by removing hard-to-test behaviors or excluding ordinary error paths. First-party adapter contracts are tested; the project does not claim coverage of llama.cpp, an operating system, or external providers.

Maintain separate deterministic code tests, provider/backend contract tests, real local-model behavioral evaluations, and hardware performance tests. Mocked inference cannot certify model quality. Strong model-evaluation results cannot certify access control or exactly-once external effects. Repeated seeded runs should be measured; a temperature setting or seed does not guarantee identical results across versions and hardware.

Every release candidate publishes test counts, denominators, supported configurations, failures, exclusions, dataset/model/tool versions, and benchmark conditions. Numerical performance budgets are set and versioned after M0 measurements. This plan makes no unsupported universal tokens-per-second, laptop-runtime, or memory-fit promise.

## 8. First implementation batch

Start US-01-01 through US-01-05; US-02-01 and US-02-02; US-03-01; US-04-01; US-07-01; and the CSV portion of US-08-01. Establish the test corpus in US-13-01 and deterministic CI in US-16-01 concurrently. These stories define a measurable slice without first building an unrestricted autonomous platform or a dynamically expanding task graph.

The first review should answer: Can a real local model request the supported tools correctly on an ordinary target laptop? Can the deterministic tool compute the right result? Can the runtime prove which file and operation produced it? Does the application fail clearly when it cannot proceed? If those questions are unresolved, adding more agents or connectors is premature.

## 9. Change control

A proposed change must identify affected product requirements, RFCs/ADRs, stories, test gates, data/network permissions, migration needs, and performance budgets. Preserve completed evidence and add focused regressions for concrete failures. New hardware/model profiles are admitted through the same evaluation contract; a model's public availability or parameter count is not sufficient. Scope expansion requires a revised estimate and explicit release-boundary decision.
