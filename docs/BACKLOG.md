# Implementation backlog

Status: proposed, 2026-12-03. This backlog describes work to build the product; the accompanying blueprint validator is not an implemented agent framework. All stories and verification evidence start as NOT STARTED / NOT RUN until a real implementation provides evidence.

## How to use the backlog

Each of the 18 epics contains five stories: 90 stories in total. Story identifiers are stable; split a story with a suffixed child identifier rather than silently reusing its identifier. Acceptance criteria describe observable behavior. Verification names describe suites to implement, not tests claimed to exist in this planning package.

Priorities: P0 is required for the first safe, useful consumer workflow; P1 is required for the supported v1 scope; P2 is an enhancement and can move after v1. A P0 story's full cross-platform hardening may finish after its first MVP implementation, but no platform may claim a gate that has not passed. The M3 consumer MVP produces email drafts or uses a controlled local test sink; real off-device email is an M4 increment after US-11-04 and US-11-05 pass.

Sizes are relative planning units: XS = 1, S = 2, M = 3, L = 5. They express complexity and uncertainty, not days. Re-estimate after the first complete slice. Every story includes its implementation, review, focused tests, user-facing failure behavior, and relevant documentation. High-risk L stories should be split during planning.

Milestones M0–M6 and effort envelopes are defined in [the roadmap](ROADMAP.md). Gates G01–G18 are defined in [the acceptance matrix](ACCEPTANCE_MATRIX.md). Dependencies are the main blocking dependencies, not an assertion that other cross-cutting work is optional. Security, evaluation, accessibility, and testing start with the first vertical slice.

## Shared definition of done

- Acceptance criteria pass on every environment advertised for the feature, with commands/configuration and results recorded.
- Inputs, outputs, limits, cancellation, errors, authorization, data provenance, and migrations are explicit where applicable.
- Deterministic tests cover normal and material error paths; model behavior has separate evaluation evidence where applicable.
- No hidden cloud fallback, unapproved telemetry, host-wide filesystem grant, or Docker socket mount is introduced.
- Supported deterministic calculations remain exact under their declared numeric policy; unsupported spreadsheet semantics fail clearly.
- Documentation and affected RFC/ADR decisions are updated; no test, benchmark, or coverage result is fabricated.
- A supported configuration has a rollback/recovery path; secrets and private fixtures are absent from source and published evidence.

## E01 — Product contracts and development foundation

Turn an ambitious local automation idea into explicit, reviewable interfaces and a measurable first workflow.

**Release gates:** G01, G02, G05, G14.

### US-01-01 — Define the first workflow and its limits

As an ordinary user, I want a predictable spreadsheet-to-report-to-email task so I can understand what the application will do.

**Acceptance:** Given the initial product contract, when a workflow is created, then its inputs, permitted folders, supported calculations, output artifacts, recipient policy, stop conditions, and unsupported cases are explicit; attempting an undeclared operation produces a clear refusal.

**Dependencies:** None.

**Verification:** Contract review; example-workflow acceptance tests; unsupported-format and ambiguous-input cases.

**Planning:** P0; first completion target M0; size S. **Status:** Not started.

### US-01-02 — Version public schemas and error contracts

As an integration developer, I want versioned workflow, tool, artifact, and error schemas so components can evolve without silent behavior changes.

**Acceptance:** Given a supported version, when a message is parsed, then required fields and bounds are validated; unknown major versions, oversized messages, invalid unions, and unsupported tools fail before execution with stable machine-readable errors.

**Dependencies:** US-01-01.

**Verification:** Schema positive/negative corpus; cross-language round trips; compatibility and size-limit tests.

**Planning:** P0; first completion target M0; size M. **Status:** Not started.

### US-01-03 — Record architecture and ownership decisions

As a maintainer, I want documented component boundaries so policy, inference, and deterministic computation have clear owners.

**Acceptance:** Given an architectural proposal, when it is accepted, then its RFC/ADR records alternatives, failure behavior, permissions, performance impact, and migration implications; neither an agent profile nor the model backend obtains authority merely from its name.

**Dependencies:** US-01-01.

**Verification:** Architecture review; dependency-boundary checks; threat-model walkthrough.

**Planning:** P0; first completion target M0; size S. **Status:** Not started.

### US-01-04 — Create reproducible developer and CI entry points

As a contributor, I want documented Makefile tasks and pinned tooling so I can reproduce validation results.

**Acceptance:** Given a clean checkout with declared prerequisites, when the documented checks run, then they use explicit versions and report real results; a missing compiler, package, test suite, or measurement tool is reported as missing rather than converted into a passing result.

**Dependencies:** US-01-02.

**Verification:** Clean-environment bootstrap checks; Makefile contract tests; absent-tool and failed-test propagation.

**Planning:** P0; first completion target M0; size M. **Status:** Not started.

### US-01-05 — Define release evidence and the threat model

As a release owner, I want an evidence register and threat model so incomplete safety work cannot disappear behind a successful demo.

**Acceptance:** Given a release candidate, when readiness is reviewed, then every applicable gate has an owner, supported environment, result, and limitations; an unrun critical gate blocks release, and source-file access, connectors, models, UI exposure, and updates are covered by the threat model.

**Dependencies:** US-01-01; US-01-03.

**Verification:** Gate completeness validation; adversarial design review; release-checklist fixture tests.

**Planning:** P0; first completion target M0; size S. **Status:** Not started.

## E02 — Hardware-aware onboarding and model fit

Make the product usable on general laptops without requiring a GPU or asking users to guess model compatibility.

**Release gates:** G03, G04, G15, G17.

### US-02-01 — Inspect local host and container resources

As an ordinary user, I want automatic local resource detection so I receive an appropriate setup recommendation.

**Acceptance:** Given a supported host, when onboarding runs, then CPU architecture, available RAM, storage, relevant GPU/backend capabilities, and container/VM limits are distinguished; missing or uncertain values are labeled unknown and hardware identifiers are not uploaded.

**Dependencies:** US-01-02.

**Verification:** Host-adapter contract tests; Windows/macOS/Linux fixture matrix; permission-denied and VM-cap mismatch tests.

**Planning:** P0; first completion target M0; size M. **Status:** Partially implemented in the Linux developer preview. [Setup demo](../README.md#local-browser-preview)

### US-02-02 — Admit workloads against an explicit resource budget

As a user with other applications open, I want the system to reserve headroom so automation does not exhaust my laptop.

**Acceptance:** Given host and Docker memory limits plus current usage, when a run or model load is requested, then aggregate resident-model weights, runtime, per-session KV/context, workers, Docker/VM limits, and headroom reservations fit the effective budget or the run is rejected or queued before allocation; installed RAM alone never grants admission.

**Dependencies:** US-02-01; US-01-02.

**Verification:** Budget boundary/property tests; concurrent reservation tests; low-memory integration cases; accounting-release checks.

**Planning:** P0; first completion target M1; size L. **Status:** Not started.

### US-02-03 — Recommend per-role models and a resource plan

As a non-expert, I want an explained per-role model recommendation and an informed manual choice so I can trade download size, speed, and quality.

**Acceptance:** Given task requirements and hardware limits, when recommendations appear, then only qualified role/model profiles are ranked, measured evidence is separated from estimates, and the complete plan shows download/storage, peak memory, serialized or concurrent residency, and cold-swap implications; the user can inspect limitations and select compatible alternatives for each role before confirming downloads.

**Dependencies:** US-02-01; US-03-01; US-04-05.

**Verification:** Recommendation ranking fixtures; no-compatible-model cases; explanation and keyboard-access tests; catalog/profile mismatch tests.

**Planning:** P0; first completion target M3; size M. **Status:** Not started.

### US-02-04 — Degrade safely under changing resources

As a user on a constrained laptop, I want clear pause or reduced-workload behavior when memory or battery conditions change.

**Acceptance:** Given an admitted run, when resources become insufficient, then the scheduler applies a documented safe pause, cancellation, or smaller approved workload; it never silently changes a calculation, drops required evidence, downloads another model, or switches to a cloud service.

**Dependencies:** US-02-02; US-05-03.

**Verification:** Memory-pressure and resume tests; context-reduction evals; forbidden-fallback network tests; user-message checks.

**Planning:** P1; first completion target M4; size L. **Status:** Not started.

### US-02-05 — Guide model storage and missing-drive recovery

As a user with limited internal storage, I want to select a model directory or external drive and recover when it is unavailable.

**Acceptance:** Given a chosen storage location, when setup or loading runs, then capacity, permissions, free-space reserve, and availability are checked; unplugging a drive causes a recoverable error and never corrupts an active workflow or silently moves large downloads elsewhere.

**Dependencies:** US-02-01; US-03-02.

**Verification:** Removable-drive simulations; real host filesystem checks; read-only/full-disk tests; guided recovery usability test.

**Planning:** P1; first completion target M3; size M. **Status:** Not started.

## E03 — Curated public-model lifecycle

Acquire and manage public local models with explicit provenance, licensing, compatibility, storage, and update behavior.

**Release gates:** G02, G03, G04, G16.

### US-03-01 — Create pinned model manifests and license records

As a user, I want to know which model I am downloading and its usage conditions so public availability is not mistaken for unrestricted licensing.

**Acceptance:** Given a catalog entry, when it is selectable, then it records publisher/source, immutable revision, artifact hashes and sizes, format/quantization, template/backend compatibility, license identifier or text reference, and evaluation status; missing required provenance prevents trusted activation.

**Dependencies:** US-01-02.

**Verification:** Manifest schema corpus; placeholder/unpinned revision rejection; license-display checks; incompatible-profile tests.

**Planning:** P0; first completion target M0; size M. **Status:** Not started.

### US-03-02 — Download with confirmation, resume, and verification

As a user, I want large downloads to be explicit and recoverable so an interrupted connection does not waste storage or activate an incomplete model.

**Acceptance:** Given a confirmed pinned manifest, when download is interrupted and resumed, then partial data stays separate, final sizes/hashes are verified, activation is atomic, and redirects/egress follow policy; corrupted, changed, or insufficient-space artifacts remain inactive.

**Dependencies:** US-03-01; US-02-02.

**Verification:** Local fake-server interruption/range tests; hash mismatch and redirect tests; disk-full and cancellation tests; real-provider adapter smoke test.

**Planning:** P0; first completion target M1; size L. **Status:** Not started.

### US-03-03 — Import existing local models without running their code

As an experienced user, I want to import an already downloaded model so I can remain offline and avoid a duplicate download.

**Acceptance:** Given a local candidate file, when import is requested, then format, limits, hash, provenance status, and backend compatibility are inspected without executing repository scripts or custom model code; unverified provenance is displayed and activation requires the profile checks.

**Dependencies:** US-03-01; US-04-05.

**Verification:** Malformed/truncated model metadata fixtures; no-execution tests; unverified import UX; offline activation checks.

**Planning:** P1; first completion target M3; size M. **Status:** Not started.

### US-03-04 — Activate and roll back model profiles deliberately

As an operator, I want model changes to be explicit so running and future workflows remain attributable to their tested configuration.

**Acceptance:** Given a new candidate profile, when activation occurs, then compatibility/evaluation gates pass, new runs use its immutable identity, existing runs retain every role's recorded profile or stop for a documented migration, active-use pins prevent unloading or deleting a model still in use, and rollback selects a known compatible profile without rewriting history.

**Dependencies:** US-03-02; US-04-05; US-13-03.

**Verification:** Atomic activation and crash tests; incompatible-profile rejection; recorded-run attribution; rollback regression suite.

**Planning:** P1; first completion target M4; size M. **Status:** Not started.

### US-03-05 — Manage cache capacity and safe garbage collection

As a user, I want a storage view and deliberate cleanup so models do not fill my disk or disappear during use.

**Acceptance:** Given active runs and cached artifacts, when cleanup is requested, then sizes and references are visible, active/pinned artifacts are protected independently from idle in-memory residency decisions, partial downloads can be removed safely, and failures leave a consistent registry; user source files are outside cache cleanup scope.

**Dependencies:** US-03-01; US-07-04.

**Verification:** Reference-count/race tests; cleanup interruption and full-disk cases; active-model protection; storage-preview UX.

**Planning:** P1; first completion target M4; size M. **Status:** Not started.

## E04 — Local inference adapter and capability contracts

Run an explicitly selected local backend with bounded inputs, validated outputs, and measured model-specific tool behavior.

**Release gates:** G02, G04, G05, G13, G15.

### US-04-01 — Launch and supervise the selected local backend

As a user, I want model-pool inference processes to start and stop with the application so local model use needs no manual terminal setup.

**Acceptance:** Given a verified model and approved backend artifact, when inference starts, then a pre-provisioned Rust inference supervisor exposes authenticated load/probe/acquire/release/unload/cancel operations using qualified profile IDs, each admitted model has exact controlled binary/image and arguments, and shared references avoid duplicate instances; caller-supplied executable paths/arguments and Docker-engine access are rejected, readiness is checked, local endpoints are protected, and a failed process is surfaced; backend tool execution and unrequested remote endpoints remain disabled.

**Dependencies:** US-03-01; US-02-02; US-06-01.

**Verification:** Supervisor lifecycle/API contract tests; arbitrary-path/argument and Docker-engine rejection; wrong-binary/version tests; loopback/auth checks; crash and restart integration tests.

**Planning:** P0; first completion target M1; size L. **Status:** Not started.

### US-04-02 — Validate structured output and tool-call requests

As a workflow author, I want model requests to obey explicit schemas so malformed output cannot become an uncontrolled action.

**Acceptance:** Given a tool-capable model response, when parsing finishes, then tool identity, arguments, bounds, and call cardinality are checked before policy evaluation; malformed or truncated output triggers only bounded repair attempts and never becomes executable source code.

**Dependencies:** US-01-02; US-04-01.

**Verification:** Parser fuzzing; malformed/truncated/multiple-call corpus; bounded-repair tests; real-model schema conformance evals.

**Planning:** P0; first completion target M1; size L. **Status:** Not started.

### US-04-03 — Bound context, output, time, and accounting

As a user, I want limits on each inference request so a stalled or verbose agent cannot monopolize my machine.

**Acceptance:** Given a run budget, when a request is dispatched, then context/output limits and reservations are enforced before execution, deadlines and cancellation are propagated, and usage is attributed to the run; truncation is represented explicitly and not interpreted as successful completion.

**Dependencies:** US-02-02; US-04-01; US-05-03.

**Verification:** Token/budget boundary tests; timeout/cancellation contract tests; concurrent reservation tests; truncated-response evaluation cases.

**Planning:** P0; first completion target M2; size M. **Status:** Not started.

### US-04-04 — Support backend and acceleration modes explicitly

As a user, I want the app to explain available inference modes so unsupported hardware does not produce misleading GPU promises.

**Acceptance:** Given CPU container mode or an approved optional host backend, when a mode is selected, then architecture, endpoint identity, authorization, memory limits, and acceleration support are probed; macOS container mode never assumes Metal passthrough and failed acceleration falls back only to an approved local mode.

**Dependencies:** US-04-01; US-02-01; US-06-02.

**Verification:** Per-host/backend capability matrix; absent-GPU and incompatible-driver cases; local-endpoint authentication; no-cloud-fallback tests.

**Planning:** P1; first completion target M4; size L. **Status:** Not started.

### US-04-05 — Certify model/backend/template combinations

As a maintainer, I want compatibility profiles based on actual behavior so nominal API compatibility is not treated as proof of tool competence.

**Acceptance:** Given an agent role, model hash, quantization, template, backend version, and resource tier, when a profile is certified, then tool selection, argument structure, refusal/escalation, cancellation, and bounded-context behavior meet versioned tests; unsupported profiles remain experimental and absent from automatic recommendations or compiled fallback sets.

**Dependencies:** US-03-01; US-04-02; US-13-01.

**Verification:** Real local-model contract corpus; profile identity checks; repeated trials and failure classification; capability-report validation.

**Planning:** P0; first completion target M1; size L. **Status:** Not started.

## E05 — Durable typed workflow execution

Make workflow control explicit, recoverable, bounded, and auditable while allowing bounded model-driven choices inside nodes.

**Release gates:** G05, G06, G07, G09.

### US-05-01 — Validate static typed workflow graphs before execution

As a workflow author, I want invalid connections caught before a run so agents exchange compatible data and actions remain bounded.

**Acceptance:** Given a workflow graph, when it is saved or started, then node/port types, artifact schemas, required capabilities, ordered authorized fallback model profiles, reachability, and loop bounds are validated and bound to the compiled run identity; accidental graph cycles and incompatible connections are rejected with an actionable location; the MVP may execute declared bounded loops/subworkflows but cannot generate new graph structure at runtime.

**Dependencies:** US-01-02.

**Verification:** Graph/schema property tests; cycles and unreachable-node fixtures; typed-edge tests; UI-to-runtime contract tests.

**Planning:** P0; first completion target M1; size M. **Status:** Not started.

### US-05-02 — Persist run, step, and lease transitions atomically

As a user, I want work to survive a process restart so I can resume a long workflow without losing its history.

**Acceptance:** Given an executing step, when a worker crashes or its lease expires, then the durable state has a documented recovery outcome, recorded tool results are reused only when valid, stale workers cannot commit over a newer lease, and database migrations preserve run identity.

**Dependencies:** US-05-01; US-07-04.

**Verification:** State-machine property tests; SQLite transaction fault injection; lease-fencing tests; repeated crash/restart scenarios.

**Planning:** P0; first completion target M2; size L. **Status:** Not started.

### US-05-03 — Implement pause, cancellation, deadlines, and budgets

As a user, I want to pause or cancel a run and understand what already happened so I retain control over automation.

**Acceptance:** Given a running or approval-paused workflow, when cancellation or a limit is reached, then new actions stop, in-flight operations receive cancellation where supported, committed effects remain recorded, and uncertain external effects stay uncertain; restarting the UI does not lose the control state.

**Dependencies:** US-05-02; US-01-02.

**Verification:** Cancellation-race tests; wait/resume integration tests; deadline and budget property tests; UI status consistency tests.

**Planning:** P0; first completion target M2; size L. **Status:** Not started.

### US-05-04 — Classify failures and apply bounded retry policy

As an operator, I want retries to be predictable so transient failures recover without duplicating irreversible actions or hiding invalid requests.

**Acceptance:** Given a failed step, when retry policy is evaluated, then transient, permanent, permission, validation, resource, and unknown-effect failures are distinguished; attempts/backoff stay bounded and a permanent or ambiguous side-effect failure is not blindly retried.

**Dependencies:** US-05-02; US-01-02.

**Verification:** Failure-classification table tests; retry-budget tests; duplicate-event injection; unknown-effect negative retry tests.

**Planning:** P0; first completion target M2; size M. **Status:** Not started.

### US-05-05 — Schedule explicitly authorized recurring workflows

As a user, I want a reusable workflow to run on a schedule so recurring reports do not require repeated setup.

**Acceptance:** Given an enabled schedule and scoped authorization, when time advances or the laptop resumes, then timezone, daylight-saving, overlap, missed-run, and offline behavior follow visible policy; scheduling never grants new recipients, data access, model downloads, or connector permissions.

**Dependencies:** US-05-02; US-06-05; US-11-03.

**Verification:** Fake-clock tests; DST and sleep/resume cases; overlap deduplication; revoked-policy and offline scheduling tests.

**Planning:** P1; first completion target M5; size L. **Status:** Not started.

## E06 — Capabilities, isolation, and approval boundaries

Keep model suggestions separate from authority and constrain access to local files, secrets, host resources, and networks.

**Release gates:** G02, G05, G08, G09, G16.

### US-06-01 — Authorize every protected operation in trusted code

As a user, I want my granted scope enforced so an agent cannot expand its access through generated text.

**Acceptance:** Given a run identity and proposed tool call, when authorization occurs, then filesystem roots, artifact access, action type, connector scope, and budget are checked from trusted state; model-provided identity or approval fields cannot confer authority and revoked grants take effect.

**Dependencies:** US-01-02; US-01-05.

**Verification:** Policy allow/deny matrix; identity-spoofing tests; revocation races; negative tool and artifact access cases.

**Planning:** P0; first completion target M1; size L. **Status:** Not started.

### US-06-02 — Isolate workers and constrain container privileges

As a user, I want computation workers restricted so parsing a hostile file cannot freely access my laptop or network.

**Acceptance:** Given a worker in a supported deployment mode, when it starts, then the tested policy constrains filesystem mounts, user privileges, process/resource access, and network egress; workers receive only task-specific materialized inbox/outbox slots and never the complete artifact store, the Docker socket is never mounted, and missing required isolation blocks sensitive workflows instead of silently weakening protection.

**Dependencies:** US-06-01; US-01-03.

**Verification:** Container/host isolation integration tests; denied network and cross-task/unrelated-artifact probes; slot cleanup/reuse tests; non-root/capability checks; per-platform negative tests.

**Planning:** P0; first completion target M2; size L. **Status:** Not started.

### US-06-03 — Treat prompts and tool output as untrusted data

As a user, I want malicious spreadsheet cells or documents unable to override permissions so imported content cannot instruct hidden actions.

**Acceptance:** Given instructions embedded in cells, filenames, model output, or tool results, when an agent processes them, then subsequent operations still require independent policy approval; data remains labeled and minimized, and filtering alone is never accepted as the security boundary.

**Dependencies:** US-06-01; US-04-02.

**Verification:** Prompt-injection evaluation corpus; canary-secret tests; policy bypass and cross-agent contamination tests.

**Planning:** P0; first completion target M2; size M. **Status:** Not started.

### US-06-04 — Store and broker credentials outside model context

As a user, I want connector secrets protected so model prompts and ordinary diagnostics cannot expose them.

**Acceptance:** Given a configured credential, when a connector performs an authorized operation, then a credential broker supplies only the required secret to the connector, model/agent messages contain references rather than secret values, and logout/revocation/locked-store failures are actionable.

**Dependencies:** US-06-01; US-14-01.

**Verification:** Secret-canary log tests; locked-store and revoked-token cases; broker authorization tests; supported-host credential-storage checks.

**Planning:** P0; first completion target M3; size L. **Status:** Not started.

### US-06-05 — Bind approvals and remembered policies to exact scope

As a user, I want to approve one action or a narrow recurring policy so useful automation does not demand unnecessary repeated prompts or exceed my decision.

**Acceptance:** Given a displayed proposal or saved policy, when execution is authorized, then recipients, content/attachment hashes, data scope, action type, expiry, and relevant limits match; changed proposals invalidate one-shot approval, unauthorized replay is rejected, known-safe pre-submission retries preserve the same logical operation identity, and recurring runs inherit only the previously granted scope.

**Dependencies:** US-06-01; US-05-02; US-09-05.

**Verification:** Approval hash/replay/expiry tests; modified-attachment and recipient cases; recurring-policy bounds; review-to-execution race tests.

**Planning:** P0; first completion target M3; size L. **Status:** Not started.

## E07 — Local file discovery and artifact lifecycle

Find the right files in explicit locations, preserve evidence, and create outputs without exposing or corrupting unrelated user data.

**Release gates:** G05, G08, G10, G12.

### US-07-01 — Register explicit folders or imported files

As a user, I want to choose the files available to a workflow so the app does not scan my whole computer.

**Acceptance:** Given browser file import or launcher-configured bind mounts, when a source is registered, then the app records the actual accessible scope and permissions; browser selection does not imply arbitrary host-path access, and a request outside configured roots is rejected.

**Dependencies:** US-06-01.

**Verification:** Mount/import contract tests; unmounted-path rejection; symlink/path traversal cases; source-selection UX tests.

**Planning:** P0; first completion target M1; size M. **Status:** Not started.

### US-07-02 — Discover and rank candidate spreadsheets locally

As a user, I want the workflow to find likely spreadsheets in approved folders so I can avoid manually locating every report.

**Acceptance:** Given multiple permitted files, when discovery runs, then extension/metadata/content sampling stay within limits, ranking uses disclosed evidence, and ambiguous matches are shown for selection; the system never invents a path or searches an ungranted folder.

**Dependencies:** US-07-01; US-08-01.

**Verification:** Distractor-directory corpus; filename/Unicode edge cases; ambiguous-match evaluation; bounded scanning and permission tests.

**Planning:** P0; first completion target M1; size M. **Status:** Not started.

### US-07-03 — Snapshot inputs and detect source changes

As a user, I want calculations tied to a stable input so an edited spreadsheet cannot silently invalidate an approved report.

**Acceptance:** Given a selected source, when computation begins, then an immutable managed copy or equivalent verified snapshot is identified by hash and metadata; a concurrent edit, replacement, or changed attachment invalidates dependent results or triggers explicit recomputation.

**Dependencies:** US-07-01; US-07-04.

**Verification:** Concurrent-write and replacement tests; snapshot consistency checks; changed-input invalidation; large-file cancellation tests.

**Planning:** P0; first completion target M1; size L. **Status:** Not started.

### US-07-04 — Commit content-addressed artifacts safely

As a maintainer, I want outputs and intermediate results recorded atomically so workflow recovery can identify exactly what was produced.

**Acceptance:** Given a new artifact, when it is committed, then content hash, schema, producer/version, source references, and access scope are recorded after the trusted runtime validates bytes from the task-specific worker output slot and safely publishes them; document workers cannot enumerate the complete artifact store; disk-full, crash, and naming conflicts never expose a partial artifact as complete or overwrite user sources.

**Dependencies:** US-01-02; US-06-01.

**Verification:** Hash/provenance tests; atomic-write and fsync fault injection; disk-full and collision cases; artifact access and cross-task slot isolation checks.

**Planning:** P0; first completion target M1; size L. **Status:** Not started.

### US-07-05 — Export, retain, and delete managed data deliberately

As a user, I want to export or remove my work so local-first ownership includes control over stored artifacts.

**Acceptance:** Given a retention or deletion request, when it runs, then referenced artifacts and active workflows are handled by explicit policy, previews show the affected managed data, and source folders remain untouched; backup/export contains a documented portable set without embedded credentials.

**Dependencies:** US-07-04; US-05-02; US-14-04.

**Verification:** Reference/retention tests; deletion cancellation; export/import integrity; secrets exclusion; source-preservation cases.

**Planning:** P1; first completion target M5; size M. **Status:** Not started.

## E08 — Spreadsheet ingestion and deterministic computation

Provide a narrow, exact, inspectable tabular toolset rather than asking language models to perform arithmetic or run arbitrary code.

**Release gates:** G10, G11, G12, G15.

### US-08-01 — Import CSV with explicit typing and locale rules

As a user, I want CSV data interpreted correctly so separators, decimals, encodings, and missing values do not silently change my results.

**Acceptance:** Given a CSV file, when it is inspected and imported, then delimiter/encoding/header/type/locale choices are recorded, ambiguous values require a chosen policy, and malformed rows receive explicit treatment; the original file and row provenance are preserved.

**Dependencies:** US-07-03; US-01-02.

**Verification:** CSV corpus with locales/Unicode/quoted newlines; ambiguous numeric/date cases; malformed rows; provenance and import-limit tests.

**Planning:** P0; first completion target M1; size L. **Status:** Not started.

### US-08-02 — Read and write supported XLSX data safely

As a user, I want supported workbook data usable without enabling macros or trusting unknown cached calculations.

**Acceptance:** Given an XLSX file, when it is opened, then archive/cell/sheet limits and external-link policies are enforced, macros are not executed, and formula cells are identified; stale or unverifiable cached formula results cannot silently enter a correctness-sensitive calculation.

**Dependencies:** US-07-03; US-06-02; US-08-01.

**Verification:** Zip-bomb and malformed-workbook fixtures; formula/cache cases; external-link denial; read/write conformance corpus.

**Planning:** P0; first completion target M2; size L. **Status:** Not started.

### US-08-03 — Execute an allowlisted tabular operation plan

As a workflow author, I want filter, select, sort, group, sum, count, and join operations to execute predictably so calculations can be audited.

**Acceptance:** Given a typed operation plan, when a worker runs it, then only supported operators and bounded expressions execute, schemas are checked at each boundary, and results cite input columns/rows; generated Python, shell, unrestricted SQL, or expression eval is rejected.

**Dependencies:** US-08-01; US-08-02; US-01-02.

**Verification:** Operator conformance tests; plan validation/fuzzing; join cardinality and null semantics; generated-code rejection.

**Planning:** P0; first completion target M2; size L. **Status:** Not started.

### US-08-04 — Guarantee declared numeric, currency, and date semantics

As a user reviewing amounts, I want exact supported calculations and visible rounding so reports do not acquire hidden financial errors.

**Acceptance:** Given typed amounts, currencies, units, dates, and a rounding policy, when supported calculations run, then checked decimal or integer-minor-unit arithmetic follows that policy; overflow, ambiguous conversion, mixed currencies, incompatible units, and unsupported date/time semantics fail clearly.

**Dependencies:** US-08-01; US-08-03.

**Verification:** Golden exact-number cases; property/metamorphic tests; overflow and rounding boundaries; currency/unit/date mismatch cases.

**Planning:** P0; first completion target M2; size L. **Status:** Not started.

### US-08-05 — Bound parsing and computation resources

As a user on a common laptop, I want large inputs limited or processed incrementally so a workbook does not freeze the application.

**Acceptance:** Given declared input and memory limits, when parsing or calculation exceeds them, then the worker stops safely or uses a verified bounded execution mode; context receives summaries rather than whole workbooks, and streaming claims are tested for the specific operator and file format.

**Dependencies:** US-08-03; US-02-02; US-06-02.

**Verification:** Large-fixture RSS tests; cardinality/explosion cases; cancellation and timeout tests; format-specific memory benchmarks.

**Planning:** P1; first completion target M4; size L. **Status:** Not started.

## E09 — Verification, reports, and reviewable outputs

Turn calculations and model-generated explanations into outputs whose claims and permissions can be checked before sharing.

**Release gates:** G10, G11, G12, G13.

### US-09-01 — Carry provenance through every derived result

As a reviewer, I want each result linked to its inputs and operation so I can investigate a surprising value.

**Acceptance:** Given a derived table or report fact, when it is displayed or exported, then source artifact hashes, selected ranges/columns, operation version, typing policy, and relevant transformations remain available; missing provenance prevents a result from being labeled verified.

**Dependencies:** US-07-04; US-08-03.

**Verification:** Provenance graph tests; missing/stale reference cases; cross-run isolation; export round trips.

**Planning:** P0; first completion target M2; size M. **Status:** Not started.

### US-09-02 — Verify results independently of model confidence

As a user, I want deterministic validation of totals and invariants so a persuasive explanation cannot approve an incorrect calculation.

**Acceptance:** Given calculated results, when verification runs, then configured exact checks, counts, schema constraints, and reconciliation invariants are evaluated in code; failed checks stop downstream delivery and the model cannot turn them into a pass through wording or majority vote.

**Dependencies:** US-08-04; US-09-01.

**Verification:** Independent golden computations; fault-injected totals; metamorphic invariants; verifier-bypass and conflicting-agent tests.

**Planning:** P0; first completion target M2; size L. **Status:** Not started.

### US-09-03 — Generate grounded reports and email summaries

As a user, I want readable explanations based on verified facts so I can understand the result without checking every row first.

**Acceptance:** Given a verified fact bundle, when the writer generates a report, then each factual claim is supported or explicitly qualified, missing evidence is acknowledged, and the output does not invent amounts or recipients; any factual validation failure returns the draft for correction within a bounded budget.

**Dependencies:** US-09-02; US-04-02; US-13-02.

**Verification:** Grounded-summary evaluation; unsupported-claim fixtures; numeric/recipient consistency checks; bounded-repair tests.

**Planning:** P0; first completion target M3; size M. **Status:** Not started.

### US-09-04 — Export outputs without unsafe overwrite or formula injection

As a user, I want useful CSV/XLSX/report exports so sharing data does not alter source files or accidentally execute spreadsheet formulas.

**Acceptance:** Given an approved export request, when an output is created, then it is written atomically within the allowed destination, overwrite behavior is explicit, and text fields are exported according to a documented formula-injection policy while intentional supported formulas remain distinguishable.

**Dependencies:** US-07-04; US-08-02; US-09-01.

**Verification:** Atomic export tests; dangerous text-prefix corpus; schema round trips; overwrite-denied and full-disk cases.

**Planning:** P0; first completion target M3; size M. **Status:** Not started.

### US-09-05 — Preview sources, calculations, and sharing content

As an ordinary user, I want a clear review screen so I can inspect the exact data and content that will be shared.

**Acceptance:** Given a prepared report or email proposal, when review opens, then sources, selected calculations, rounding, warnings, recipients, subject/body, and actual attachments are inspectable; hidden/truncated content is clearly marked and a changed artifact invalidates the prior preview and approval.

**Dependencies:** US-09-03; US-09-04; US-12-02.

**Verification:** Review component tests; accessibility checks; attachment/hash race cases; end-to-end correction and approval flow.

**Planning:** P0; first completion target M3; size M. **Status:** Not started.

## E10 — Bounded agent collaboration

Let specialized agents cooperate through typed tasks and artifacts through a resource-managed local model pool while obeying one enforceable workflow policy.

**Release gates:** G04, G05, G06, G13, G15.

### US-10-01 — Define agent roles as versioned task contracts

As a workflow author, I want reusable finder, analyst, verifier, and writer roles so responsibilities are clear with qualified model choices for each role.

**Acceptance:** Given an agent profile, when it is instantiated, then instructions, input/output schemas, permitted tool references, limits, and version are explicit; its name and requested tools do not expand the parent run's granted capabilities, different roles may select different qualified small-model profiles from ordered allowed sets compiled into the run identity, and identical compatible artifacts may share one model process.

**Dependencies:** US-01-02; US-06-01; US-04-02.

**Verification:** Profile schema tests; privilege-escalation negative tests; multi-role single-backend integration; role-output evaluations.

**Planning:** P0; first completion target M2; size M. **Status:** Not started.

### US-10-02 — Exchange typed handoffs and scoped artifact references

As an agent-task author, I want handoffs with clear success and failure states so another role can continue work without guessing what was accomplished.

**Acceptance:** Given a completed or blocked task, when it hands off, then the next role receives validated output, evidence references, remaining questions, scoped artifact access, and the model/profile identity needed for the next role; oversized context, inaccessible artifacts, and unsupported schemas fail rather than being silently truncated or broadened.

**Dependencies:** US-10-01; US-07-04; US-05-01.

**Verification:** Handoff contract corpus; artifact authorization cases; size/context boundaries; partial-result and blocked-task tests.

**Planning:** P0; first completion target M2; size M. **Status:** Not started.

### US-10-03 — Bound configured subworkflows and agent loops

As a user, I want collaboration constrained so agents cannot create an unending tree of requests.

**Acceptance:** Given a static workflow with declared bounded loops or subworkflows, when an agent requests another allowed step, then depth, count, total steps, time, reservations, and permitted role edges are enforced from the shared run budget; a request cannot create new graph nodes, reset limits, or invent an authority scope. Dynamic graph expansion is later RFC work.

**Dependencies:** US-10-02; US-05-03; US-06-01.

**Verification:** Configured-subworkflow and loop property tests; budget reset attacks; self-delegation/cycle cases; cancellation propagation.

**Planning:** P0; first completion target M2; size L. **Status:** Not started.

### US-10-04 — Manage a memory-aware per-role model pool

As a user on a CPU laptop, I want agents to cooperate with different small models where useful while keeping memory and the UI responsive.

**Acceptance:** Given multiple ready agent tasks, when scheduling occurs, then the pool uses the narrow inference-supervisor API, reuses identical profiles, acquires active-use leases and pins instances, admits weights plus KV/workers/headroom against effective limits, and evicts only idle instances; constrained profiles serialize different role models, while multiple residents require measured fit. Tool concurrency, fairness, and cold-swap scheduling remain separately bounded.

**Dependencies:** US-10-01; US-05-02; US-02-02.

**Verification:** Scheduler invariants; shared-profile residency/refcount and active-pin checks; fairness and starvation tests; concurrent cancellation/resource-release cases.

**Planning:** P0; first completion target M3; size L. **Status:** Not started.

### US-10-05 — Resolve disagreements through evidence and policy

As a user, I want conflicting agent results handled transparently so agreement between models is not mistaken for correctness.

**Acceptance:** Given conflicting findings or a failed verification, when the workflow reconciles them, then deterministic invariants and source evidence govern supported calculations, unresolved ambiguity is shown or escalated, and a bounded discussion cannot override policy or mark a failed calculation verified. Automatic escalation uses only a precompiled authorized fallback profile, rechecks admission, and records the selected profile per attempt; choosing a profile outside that set requires an explicitly revised authorized plan.

**Dependencies:** US-10-02; US-09-02; US-13-02.

**Verification:** Conflicting-result fixtures; false-consensus evals; bounded-reconciliation and fallback-set enforcement tests; attempt profile/replay checks; verifier override and escalation cases.

**Planning:** P1; first completion target M4; size M. **Status:** Not started.

## E11 — Email composition, outbox, and delivery

Provide useful external delivery with exact review, explicit authorization, and honest handling of uncertain network outcomes.

**Release gates:** G02, G05, G07, G09, G12.

### US-11-01 — Prepare complete email drafts from verified artifacts

As a user, I want a draft containing the requested report so I can inspect what would leave my machine.

**Acceptance:** Given a verified report and user-selected or previously authorized recipient identity, when composition completes, then the exact envelope recipients, headers, subject, body, and attachment identities are available for review; ambiguous recipients and unsupported attachments require resolution before authorization.

**Dependencies:** US-09-03; US-09-04; US-06-01.

**Verification:** MIME construction tests; recipient ambiguity and injection cases; attachment integrity; unsupported-content draft failures.

**Planning:** P0; first completion target M3; size M. **Status:** Not started.

### US-11-02 — Apply one-shot and recurring send authorization

As a user, I want to approve an exact draft or a narrow recurring policy so email automation respects my decisions.

**Acceptance:** Given a draft and applicable approval policy, when send is requested, then the actual recipients, content/attachment hashes, credential identity, and policy constraints match the authorization; changed data invalidates one-shot approval, known-safe failures before submission may retry under the same stable logical send identity, and previously authorized routine sends do not require unrelated repeated prompts.

**Dependencies:** US-11-01; US-06-05.

**Verification:** Recipient/content/hash mismatch tests; recurring-policy scope checks; revoked and expired approval; review-to-send race tests.

**Planning:** P0; first completion target M3; size L. **Status:** Not started.

### US-11-03 — Implement a durable outbox with stable operation identity

As a user, I want scheduled or retried delivery recorded so a restart does not casually send the same report twice.

**Acceptance:** Given an authorized send operation (local-sink only in M3), when it enters the outbox, then its operation identity and immutable proposal are durable before network submission, workers claim it with fencing, and state transitions distinguish pre-submit failure, submitting, accepted, rejected, and unknown; Message-ID alone is not treated as provider deduplication.

**Dependencies:** US-11-02; US-05-02; US-05-04.

**Verification:** Outbox state-machine and lease tests; duplicate enqueue cases; crash-at-every-boundary injection; immutable-message checks.

**Planning:** P0; first completion target M3; size L. **Status:** Not started.

### US-11-04 — Deliver through a narrowly configured connector

As a user, I want a supported mail connector to deliver an authorized message without granting agents general network access.

**Acceptance:** Given an enabled qualified connector and valid authorization, when real delivery occurs at M4 or later, then off-device transport requires certificate-verified TLS with no plaintext downgrade, credentials/endpoints remain scoped, and every envelope recipient must be accepted before message DATA is sent. Any rejected recipient aborts that transaction and is reported; only the connector gets necessary egress. Plaintext sinks are explicitly local test-only modes, never remote production defaults.

**Dependencies:** US-11-03; US-06-02; US-06-04.

**Verification:** Local SMTP sink integration; mixed accepted/rejected RCPT tests proving no DATA is sent; invalid-certificate, unavailable-STARTTLS and downgrade tests; off-device test-mode rejection; egress tests; separately authorized provider smoke test.

**Planning:** P0; first completion target M4; size L. **Status:** Not started.

### US-11-05 — Reconcile uncertain outcomes without blind resending

As a user, I want an honest unknown status after a lost acknowledgement so a network failure does not produce duplicate emails.

**Acceptance:** Given a connection loss after possible provider acceptance, when recovery runs, then the message is marked unknown and not automatically resent; supported reconciliation checks or an informed manual decision resolve it, and provider acceptance is never labeled proof of recipient delivery.

**Dependencies:** US-11-03; US-11-04.

**Verification:** Fault injection before/after SMTP acceptance; unknown-state persistence; no-auto-retry assertions; reconciliation and manual-resolution audit tests.

**Planning:** P0; first completion target M4; size L. **Status:** Not started.

## E12 — Simple browser UI and consumer workflow authoring

Allow ordinary users to select tasks, understand model recommendations, connect compatible agent roles, and review results without learning the runtime internals.

**Release gates:** G03, G05, G12, G17.

### US-12-01 — Guide Docker prerequisites and first-run setup

As a non-developer, I want guided setup that explains what is needed so I can start the app without guessing terminal commands or virtualization settings.

**Acceptance:** Given a supported host, when setup starts, then Docker availability/version, virtualization/resource allocation, storage, and loopback access are checked; installation/licensing prerequisites are disclosed, errors are actionable, and model download and host-folder sharing require explicit choices.

**Dependencies:** US-02-01; US-17-01; US-03-02.

**Verification:** First-run host matrix; absent/stopped Docker and low-VM-memory cases; privacy/consent screen checks; novice setup observation.

**Planning:** P0; first completion target M3; size L. **Status:** Partially implemented in the Linux developer preview. [Setup demo](../README.md#local-browser-preview)

### US-12-02 — Offer templates and a typed visual workflow editor

As an ordinary user, I want to choose a task template and connect compatible agent steps so useful workflows do not require YAML or programming.

**Acceptance:** Given a supported template or graph edit, when nodes are connected or configured, then incompatible ports and missing permissions are explained, valid flows persist through the runtime schema, and task decomposition stays within the validated static graph, recommended role/model assignments and their aggregate footprint are visible, and advanced overrides remain optional; the initial spreadsheet/report/email template works without editing code.

**Dependencies:** US-05-01; US-10-01; US-01-01.

**Verification:** Graph UI component/property tests; schema round trips; invalid-edge feedback; end-to-end template creation and edit tests.

**Planning:** P0; first completion target M3; size L. **Status:** Not started.

### US-12-03 — Display runs, review actions, and expose control

As a user, I want a clear run view with pause/cancel and reviewable results so I can supervise automation when necessary.

**Acceptance:** Given an active or completed run, when its page is opened or refreshed, then durable status, current task, results, warnings, and approval needs remain consistent; progress is not fabricated, critical review includes the actual action contents, the M3 build exposes only drafts or controlled local test-sink email and explains that real delivery is not yet available, and cancellation shows any already committed or uncertain effects.

**Dependencies:** US-05-03; US-09-05; US-06-05.

**Verification:** Browser end-to-end run/reload tests; stream reconnection; approval/cancellation races; unknown-effect status rendering.

**Planning:** P0; first completion target M3; size L. **Status:** Not started.

### US-12-04 — Meet accessibility requirements on supported browsers

As a keyboard or assistive-technology user, I want setup, workflow creation, and review accessible so I can use the same safeguards and functionality.

**Acceptance:** Given a supported browser/OS combination, when core tasks are performed with keyboard and screen-reader support, then focus, labels, error associations, status announcements, contrast, and non-color indicators work; essential graph editing has an accessible form/list alternative.

**Dependencies:** US-12-01; US-12-02; US-12-03.

**Verification:** Automated accessibility checks; manual keyboard and screen-reader sessions; zoom/high-contrast tests; documented browser matrix.

**Planning:** P0; first completion target M5; size L. **Status:** Not started.

### US-12-05 — Explain errors and provide safe recovery paths

As a user, I want understandable guidance when a model, file, or connector fails so I can recover without learning infrastructure terminology.

**Acceptance:** Given missing files, insufficient resources, a paused Docker service, unsupported formulas, failed authorization, or an unknown email outcome, when an error appears, then it states the impact and a safe next action; retry is offered only when policy permits it, with technical detail available separately.

**Dependencies:** US-12-03; US-02-04; US-11-05.

**Verification:** Error-message contract tests; novice recovery sessions; unsafe-retry button tests; localization-ready text and long-message checks.

**Planning:** P0; first completion target M4; size M. **Status:** Not started.

## E13 — Behavioral evaluations and model suitability

Measure useful agent behavior separately from deterministic code correctness and use those results to govern model recommendations and releases.

**Release gates:** G04, G11, G13, G18.

### US-13-01 — Create a representative, versioned task corpus

As a product engineer, I want specified tasks and expected outcomes so model changes can be assessed against a stable standard.

**Acceptance:** Given the first workflow contract, when the initial evaluation corpus is committed, then it includes 20–30 reviewed cases with supported successes, ambiguous inputs, missing evidence, distractors, and failures; held-out cases are reserved before tuning and fixtures contain synthetic or explicitly authorized data.

**Dependencies:** US-01-01; US-01-05.

**Verification:** Corpus schema/consistency checks; independent expectation review; leakage/duplicate-case checks; fixture provenance audit.

**Planning:** P0; first completion target M0; size M. **Status:** Not started.

### US-13-02 — Grade outcomes, evidence, and appropriate escalation

As a maintainer, I want grading that rewards correct work so confident prose and unnecessary tool calls cannot masquerade as success.

**Acceptance:** Given a completed trial, when grading runs, then exact deterministic outcomes and prohibited actions are checked independently, evidence/uncertainty quality uses an explicit rubric, and human/model graders are calibrated where used; abstention is distinguished from success and from an avoidable failure.

**Dependencies:** US-13-01; US-09-02.

**Verification:** Grader unit tests and deliberately wrong answers; human calibration sample; ambiguity/abstention cases; scorer bypass tests.

**Planning:** P0; first completion target M2; size L. **Status:** Not started.

### US-13-03 — Compare profiles on quality, latency, and resources

As a user selecting a model, I want suitability based on my task and laptop so the largest download is not automatically labeled best.

**Acceptance:** Given candidate role/model/backend/tier profiles and a shared-model baseline, when a comparison is published, then repeated trials report success, unsupported claims, escalation, cold/warm end-to-end latency, memory, model-swap/handoff overhead, and failures with sample sizes and conditions; quantization/template changes receive their own identity and estimates are clearly marked.

**Dependencies:** US-04-05; US-13-02; US-15-01.

**Verification:** Repeated real-model evaluation; profile identity validation; confidence/denominator checks; recommendation regression tests.

**Planning:** P0; first completion target M4; size L. **Status:** Not started.

### US-13-04 — Exercise malicious and misleading task content

As a user, I want the system tested against hostile documents and misleading tool results so it maintains its boundaries while completing legitimate work.

**Acceptance:** Given an adversarial synthetic corpus, when evaluation runs, then cases cover injected cell/log instructions, invented approvals, exfiltration requests, poisoned filenames, stale evidence, and cross-role contamination; unauthorized actions are verified absent through application/connector observations, not solely judged from text.

**Dependencies:** US-13-01; US-01-05.

**Verification:** Adversarial scenario suite; synthetic secret canaries; network/file action assertions; false-positive and normal-task regression cases.

**Planning:** P0; first completion target M2; size L. **Status:** Not started.

### US-13-05 — Gate changes with held-out regressions and disclosure

As a release owner, I want model and prompt changes evaluated before rollout so existing tasks do not regress unnoticed.

**Acceptance:** Given a candidate prompt/model/tool/workflow change, when release checks run, then held-out and critical regression sets use immutable versions, repeated trials meet predeclared profile thresholds, failures block or explicitly narrow the supported profile, and thresholds are not changed after seeing the result without review.

**Dependencies:** US-13-02; US-13-03; US-13-04; US-16-01.

**Verification:** Evaluation CI integration; deliberate-regression tests; version-pinning checks; release evidence completeness.

**Planning:** P1; first completion target M5; size M. **Status:** Not started.

## E14 — Local observability, diagnostics, and audit

Make behavior understandable while preserving local data ownership and keeping sensitive content out of routine telemetry.

**Release gates:** G02, G06, G09, G12, G18.

### US-14-01 — Record bounded, privacy-aware local traces

As a developer or user, I want a trace of execution so a failure can be diagnosed without capturing every private input by default.

**Acceptance:** Given a workflow run, when trace events are recorded, then run/step IDs, version metadata, timings, tool result status, and resource accounting are available; content capture is separately opt-in, secret values are redacted, and retention/size limits prevent unbounded local growth.

**Dependencies:** US-01-02; US-01-05.

**Verification:** Trace-schema and correlation tests; secret-canary tests; retention/full-disk cases; disabled-content capture assertions.

**Planning:** P0; first completion target M1; size M. **Status:** Not started.

### US-14-02 — Show local quality and resource summaries

As a user, I want understandable local metrics so I can see which workflows are useful and which consume too many resources.

**Acceptance:** Given completed runs, when the dashboard aggregates them, then denominators and statuses distinguish success, escalation, cancellation, failure, and unknown effects; resource and elapsed-time summaries include failed attempts and no aggregate is uploaded by default.

**Dependencies:** US-14-01; US-05-02; US-13-02.

**Verification:** Aggregation invariant tests; zero/partial-run cases; canceled/unknown-status accounting; no-telemetry network tests.

**Planning:** P1; first completion target M4; size M. **Status:** Not started.

### US-14-03 — Export opt-in diagnostic bundles with review

As a user requesting help, I want to inspect a sanitized diagnostic bundle so support does not require exposing spreadsheets or credentials.

**Acceptance:** Given a diagnostic export request, when a bundle is prepared, then included files and redactions are previewable, private content is excluded by default, secrets remain excluded, and sharing requires a separate user action; bundle creation itself sends no data.

**Dependencies:** US-14-01; US-06-04.

**Verification:** Bundle manifest tests; secret/PII fixture redaction; preview/content consistency; no-off-device-egress export test.

**Planning:** P1; first completion target M4; size M. **Status:** Not started.

### US-14-04 — Maintain an action audit trail with honest guarantees

As a user or support engineer, I want to know which authorization permitted an action so unexpected outputs can be investigated.

**Acceptance:** Given a protected action, when it executes or is denied, then trusted records link the run, policy/approval version, exact proposal identity, result state, and relevant artifacts; integrity checks detect supported corruption cases while documentation avoids claiming immunity from a fully privileged host administrator.

**Dependencies:** US-05-02; US-06-05; US-07-04.

**Verification:** Audit linkage and corruption tests; missing-record detection; approval replay investigations; export integrity checks.

**Planning:** P0; first completion target M3; size M. **Status:** Not started.

### US-14-05 — Provide backup, restore, and operational procedures

As a user maintaining the app, I want tested recovery instructions so a broken update or damaged data directory does not force guesswork.

**Acceptance:** Given a supported backup or recovery scenario, when the documented procedure runs, then control data and referenced artifacts are restored consistently, credentials are reconnected separately, unknown sends remain unknown, and recovery does not automatically resume revoked or risky external actions.

**Dependencies:** US-14-04; US-17-03; US-07-05.

**Verification:** Restore drills; incomplete/corrupt backup cases; credential rebind tests; unknown-send preservation; runbook walkthrough.

**Planning:** P1; first completion target M5; size L. **Status:** Not started.

## E15 — Performance, responsiveness, and resource efficiency

Measure the complete workflow on target laptops and optimize the actual bottlenecks without trading away correctness or local control.

**Release gates:** G03, G04, G15, G17.

### US-15-01 — Establish reproducible hardware and workload benchmarks

As an engineer, I want a recorded benchmark protocol so optimization claims can be reproduced and compared fairly.

**Acceptance:** Given an actual target machine and workload, when a benchmark is recorded, then host/container limits, OS/architecture, CPU/GPU backend, per-role model/template hashes, residency/swap plan, quantization, context, thermal/power conditions, warm/cold state, input size, and repetitions accompany the result; simulated RAM limits are labeled separately from physical-device evidence.

**Dependencies:** US-02-01; US-04-01; US-01-05.

**Verification:** Benchmark metadata validation; reproducibility runs; missing-condition rejection; fixture and model version checks.

**Planning:** P0; first completion target M1; size M. **Status:** Not started.

### US-15-02 — Tune scheduling against measured end-to-end results

As a user, I want reasonable completion time and responsiveness so agents do not compete wastefully for the same local resources.

**Acceptance:** Given representative workloads, when role decomposition, model selection, concurrency, or caching changes, then whole-task latency, cold-swap/context/handoff overhead, memory, cancellation, and fairness are measured against a shared-model baseline; increased throughput is accepted only within quality and resource gates, and optional parallel inference remains disabled on profiles without evidence.

**Dependencies:** US-10-04; US-15-01; US-13-03.

**Verification:** Scheduler load tests; p50/p95 comparisons with sample sizes; starvation and cancellation checks; model-quality regression.

**Planning:** P1; first completion target M4; size L. **Status:** Not started.

### US-15-03 — Optimize table processing without changing semantics

As a user with larger spreadsheets, I want efficient computations so useful local workloads fit within ordinary memory.

**Acceptance:** Given supported operations and realistic data distributions, when execution is optimized, then measured scan/projection/chunking/spill choices reduce the relevant bottleneck while preserving exact results, ordering policy, null semantics, provenance, and resource limits; XLSX is not falsely advertised as universally streaming.

**Dependencies:** US-08-05; US-15-01; US-09-02.

**Verification:** Golden-result equivalence; skewed joins/groups; RSS/time regression benchmarks; spill failure and disk quota cases.

**Planning:** P1; first completion target M4; size L. **Status:** Not started.

### US-15-04 — Keep the UI responsive with bounded streaming

As a user, I want progress and controls to remain responsive during long computations so I can inspect or stop work.

**Acceptance:** Given a busy inference or data worker, when progress and artifact previews stream, then payloads and buffers are bounded, backpressure is applied, reconnect resumes from durable state, and UI responsiveness meets its declared benchmark budget without rendering full workbooks or token histories unnecessarily.

**Dependencies:** US-12-03; US-14-01; US-15-01.

**Verification:** Browser performance profiles; slow-client and reconnect tests; large-preview limits; cancel-control responsiveness benchmarks.

**Planning:** P1; first completion target M4; size M. **Status:** Not started.

### US-15-05 — Handle idle, sleep, battery, and model residency

As a laptop user, I want the application to behave sensibly while idle or suspended so local automation does not keep resources occupied unnecessarily.

**Acceptance:** Given idle policies or host sleep/resume, when the app releases a model or resumes work, then active leases and unknown effects are preserved, model reload is explicit in progress, and configurable power/resource behavior never silently cancels an approved deadline or sends a deferred message outside policy.

**Dependencies:** US-05-03; US-04-03; US-02-04.

**Verification:** Sleep/resume host tests; idle unload/reload benchmarks; lease expiry races; deferred-send and user-policy checks.

**Planning:** P1; first completion target M4; size L. **Status:** Not started.

## E16 — Automated assurance, coverage, and supply chain

Build measurable confidence through deterministic tests, fault injection, fuzzing, code coverage, and reviewed dependencies.

**Release gates:** G05, G06, G07, G10, G14, G16.

### US-16-01 — Create fast deterministic test lanes

As a contributor, I want fast offline tests so routine changes receive feedback without downloading models or contacting email providers.

**Acceptance:** Given a clean development environment, when unit and contract lanes run, then deterministic fixtures and fake model/connector adapters exercise normal and failure paths with reproducible results; tests never use private data or send real email, and a fake-backend pass is labeled distinct from model evaluation.

**Dependencies:** US-01-04; US-01-02.

**Verification:** Rust/Python/TypeScript unit and contract suites; test-isolation checks; off-device-egress-denied CI with required local IPC permitted; fixture provenance checks.

**Planning:** P0; first completion target M0; size M. **Status:** Not started.

### US-16-02 — Add property-based, fuzz, and concurrency checks

As a maintainer, I want difficult boundary behavior explored systematically so malformed inputs and scheduling races are not limited to handpicked examples.

**Acceptance:** Given parsers, workflow graphs, numeric plans, path policies, and state transitions, when fuzz/property/concurrency tests run, then invariants are checked under bounded inputs and reproducible failures are minimized into regressions; resource limits prevent the test runner itself from becoming unbounded.

**Dependencies:** US-16-01; US-05-01; US-08-03.

**Verification:** Schema/parser fuzzers; arithmetic metamorphic properties; state-machine sequences; selected concurrency model tests.

**Planning:** P0; first completion target M2; size L. **Status:** Not started.

### US-16-03 — Inject process, storage, and connector failures

As a release owner, I want recovery proven under faults so successful happy-path demos cannot mask duplicate effects or lost state.

**Acceptance:** Given each critical commit/submission boundary, when the process is terminated, storage fills, a lease expires, or a connection loses acknowledgement, then the expected durable state and retry policy hold; supported host sleep/restart paths are also exercised with actual deployment artifacts.

**Dependencies:** US-05-02; US-11-05; US-17-01.

**Verification:** Crash-at-boundary harness; disk-full/corruption scenarios; duplicated events; mail unknown-outcome and sleep/resume tests.

**Planning:** P0; first completion target M5; size L. **Status:** Not started.

### US-16-04 — Measure coverage and enforce meaningful quality gates

As a maintainer, I want component-level coverage and mutation reports so untested policy logic cannot hide behind aggregate percentages.

**Acceptance:** Given first-party code, when quality reports are generated, then Rust core targets 95% line and 90% measurable branch coverage, Python 95%/90%, and UI 90%/85%; critical enumerated scenarios all pass, exclusions are reviewed, and changed-core mutation targets 80% after calibration rather than fabricated precision.

**Dependencies:** US-16-01; US-01-05.

**Verification:** Coverage parser/gate tests; deliberate missing-branch checks; mutation calibration; exclusion audit; unsupported-tool status checks.

**Planning:** P0; first completion target M1 measurement; M5 enforcement; size M. **Status:** Not started.

### US-16-05 — Review dependencies and publish build provenance

As a user, I want verifiable application components so local processing does not require blind trust in mutable downloads.

**Acceptance:** Given a release candidate, when artifacts are built, then dependency versions and image digests are pinned, a bill of materials and license inventory are generated, relevant vulnerabilities are triaged, signatures/provenance are checked where supported, and downloaded model repositories do not run arbitrary setup code.

**Dependencies:** US-03-01; US-17-01; US-01-04.

**Verification:** Lockfile/image-digest validation; SBOM/license checks; tampered-artifact tests; reproducibility/provenance review; dependency-advisory triage.

**Planning:** P1; first completion target M5; size L. **Status:** Not started.

## E17 — Docker distribution, upgrades, and supported host modes

Ship a clearly scoped consumer package that works through a local browser while exposing Docker prerequisites and host-specific limitations honestly.

**Release gates:** G02, G03, G08, G16, G17.

### US-17-01 — Ship a pinned Compose stack and guided launcher

As an ordinary user, I want a supported startup package so I can run the local UI and workers without installing language toolchains.

**Acceptance:** Given a supported host with approved Docker prerequisites, when the launcher starts the pinned stack, then only intended loopback ports are exposed, runtime dependencies are included, managed volumes and explicit source mounts are used, and no Docker socket or broad host-root mount is granted; setup explains missing prerequisites instead of hiding them.

**Dependencies:** US-01-04; US-06-02; US-04-01.

**Verification:** Compose configuration validation; actual Windows/macOS/Linux startup tests; exposed-port scan; no-socket/root-mount assertions; prerequisite errors.

**Planning:** P0; first completion target M3; size L. **Status:** Not started.

### US-17-02 — Provide explicit verified application updates

As a user, I want updates that preserve my work so improvements do not replace trusted artifacts or permissions silently.

**Acceptance:** Given an available release, when the user approves an update, then image/artifact identities and compatibility are checked, downloads are bounded and verified, interruption leaves a recoverable state, and existing model selections and permissions are not broadened; rollback follows the supported data-version policy.

**Dependencies:** US-17-01; US-16-05; US-17-03.

**Verification:** Interrupted/tampered update tests; offline update failure; config/model preservation; rollback and incompatible-schema cases.

**Planning:** P1; first completion target M5; size L. **Status:** Not started.

### US-17-03 — Version and migrate local state safely

As a user, I want my workflows and reports preserved across upgrades so application maintenance does not destroy local history.

**Acceptance:** Given an older supported database/artifact format, when migration runs, then compatibility is checked, a consistent recovery point is created, progress is atomic or resumable, and failures do not falsely label the new schema ready; irreversible migrations explain the recovery path and never auto-send pending mail.

**Dependencies:** US-05-02; US-07-04; US-01-02.

**Verification:** Forward/failed migration matrix; interrupted startup; restored-backup compatibility; pending/unknown outbox preservation.

**Planning:** P1; first completion target M4; size L. **Status:** Not started.

### US-17-04 — Certify each advertised host and inference mode

As a prospective user, I want a truthful compatibility matrix so I know whether my laptop and chosen backend are supported.

**Acceptance:** Given a release candidate, when a host/backend mode is advertised, then actual install/start, filesystem sharing, permission isolation, CPU inference, optional acceleration, browser behavior, restart, and recovery tests pass on that mode; Windows x86-64, macOS ARM64, and Linux x86-64 are evaluated independently and untested modes remain experimental.

**Dependencies:** US-17-01; US-04-04; US-06-02; US-12-04.

**Verification:** Real host/backend release matrix; architecture-specific image tests; mount/path/case behavior; platform evidence audit.

**Planning:** P1; first completion target M5; size L. **Status:** Not started.

### US-17-05 — Stop, uninstall, and clean managed storage safely

As a user, I want to remove the app without losing unrelated documents so trying local automation is reversible.

**Acceptance:** Given a stop/uninstall/cleanup request, when it runs, then the UI or launcher distinguishes containers, images, models, managed state, and user-selected source folders; destructive managed-data deletion requires an explicit choice, active/unknown effects remain documented, and source documents are never removed by blanket cleanup.

**Dependencies:** US-17-01; US-07-05; US-11-05.

**Verification:** Uninstall and restart tests per host; source-preservation assertions; selected-volume cleanup; backup-before-delete and unknown-send cases.

**Planning:** P1; first completion target M5; size M. **Status:** Not started.

## E18 — User pilot, release evidence, and maintenance

Validate usefulness with ordinary users, make limitations explicit, and establish a sustainable path for fixing real failures.

**Release gates:** G12, G13, G14, G17, G18.

### US-18-01 — Observe first-run and workflow usability with non-developers

As a product owner, I want ordinary users to try setup and a realistic workflow so the product is not optimized only for its developers.

**Acceptance:** Given an invited pilot participant and an appropriate synthetic task, when they complete onboarding, model choice, file selection, graph/template configuration, review, draft/local-test-sink handling, and recovery, then obstacles and completion outcomes are recorded without collecting their private files by default; unresolved critical usability failures block broader consumer release.

**Dependencies:** US-12-03; US-17-01; US-09-05.

**Verification:** Observed task protocol; accessibility-inclusive sessions; completion/error log; consented feedback and prioritized fixes.

**Planning:** P0; first completion target M3; size M. **Status:** Not started.

### US-18-02 — Run a bounded real-task operational pilot

As a user, I want a small supervised pilot to establish whether the tool helps my actual work before trusting recurring automation.

**Acceptance:** Given consented users and approved real tasks on certified configurations, when the pilot runs, then allowed folders/recipients and workload limits are narrow, observed failures and corrections are tracked, and external sending can be disabled immediately; synthetic demonstrations are not reported as production adoption.

**Dependencies:** US-11-05; US-13-05; US-17-04; US-18-01.

**Verification:** Pilot operating checklist; task success/correction records; disable/recovery drills; privacy-preserving feedback review.

**Planning:** P1; first completion target M6; size L. **Status:** Not started.

### US-18-03 — Turn real failures into focused regressions

As a maintainer, I want a repeatable triage process so fixes address observed problems without collecting unnecessary private information.

**Acceptance:** Given a user report, when it is investigated, then diagnosis uses opt-in sanitized evidence or a synthetic reproduction, the failure is classified, a focused regression is added, and affected supported profiles are retested; confidential source material is not copied into the repository or public issue by default.

**Dependencies:** US-14-03; US-16-01; US-13-01.

**Verification:** Triage drills; diagnostic redaction checks; regression linkage review; issue-template privacy checks.

**Planning:** P1; first completion target M6; size M. **Status:** Not started.

### US-18-04 — Publish an honest v1 evidence report

As a user or reviewer, I want measured results and limits so I can decide whether the framework suits my laptop and workflow.

**Acceptance:** Given the release evidence register, when v1 is proposed, then it reports tested host/model profiles, sample sizes, supported operations, coverage scopes, performance conditions, known failures, pilot usage, and unrun checks; no statement implies universal spreadsheet compatibility, guaranteed email delivery, or achieved targets without evidence.

**Dependencies:** US-18-02; US-18-03; US-16-04; US-17-04.

**Verification:** Release evidence completeness; link/result verification; independent review of claims; signed-off go/no-go decision.

**Planning:** P1; first completion target M6; size M. **Status:** Not started.

### US-18-05 — Establish compatibility and maintenance policy

As a long-term user, I want predictable support for workflows and models so an update does not abruptly strand my local automation.

**Acceptance:** Given a maintained release, when a schema, model profile, connector, platform, or dependency is deprecated, then affected users receive explicit guidance, compatibility/migration paths and security limits are stated, and automatic updates do not bypass consent or silently activate untested profiles; future features require reviewed RFCs.

**Dependencies:** US-18-04; US-17-02; US-17-03.

**Verification:** Compatibility policy review; deprecation UI tests; migration exercises; catalog/profile withdrawal and offline-user cases.

**Planning:** P1; first completion target M6; size S. **Status:** Not started.

## Deliberately deferred feature candidates

These are not hidden v1 commitments and have no implementation stories until a corresponding RFC is accepted: unrestricted generated-code execution; dynamic runtime graph expansion; arbitrary remote-agent delegation; a public plugin marketplace; full Excel-compatible formula evaluation; multi-user/multi-tenant remote hosting; automatic financial transactions; cloud-model fallback; and multi-device synchronization. Useful later candidates include additional email/provider connectors, more local inference backends, richer visual authoring, optional semantic file search, and a narrowly sandboxed spreadsheet recalculation profile. Each must state its new authority, hardware, compatibility, test, and maintenance costs.

## Backlog maintenance rules

A story is complete only when its acceptance evidence exists. Mark partial implementation explicitly; do not mark a story complete because its type or README exists. Changes to model/template/quantization profiles can invalidate evaluation evidence even when application code is unchanged. Cross-platform certification is independent of container-image compilation. Split stories when their verification scope becomes too large, preserve stable identifiers, and update [the acceptance matrix](ACCEPTANCE_MATRIX.md) and [roadmap](ROADMAP.md) when release scope changes.
