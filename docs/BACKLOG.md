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

**Planning:** P0; first completion target M0; size M. **Status:** Not started.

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
