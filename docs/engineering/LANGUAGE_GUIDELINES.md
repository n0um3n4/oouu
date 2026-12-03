# Language and implementation guidelines

Status: proposed engineering policy for the future framework. This package contains a blueprint and executable specification checks, not an implemented runtime. Last reviewed: 2026-12-03.

## 1. Give each language a bounded responsibility

| Component | Language | Responsibility | Boundary |
| --- | --- | --- | --- |
| Core, CLI, scheduler, policy, durable state, artifact broker | Rust | Own authorization, lifecycle, accounting, recovery and persistence | Containerized local service; all effects authorized here |
| Local inference | Upstream C++ through llama.cpp | Load and execute approved model artifacts | Separately supervised process with a pinned protocol adapter |
| Spreadsheet tools | Python | Execute declared data operations and inspect approved workbook snapshots | Isolated process with bounded requests and artifact handles |
| Local browser interface | TypeScript | Onboarding, agents/tasks, automatic or guided model choice, evidence and recovery | Authenticated localhost API to Rust; no independent tool execution |
| State and migration scripts | SQL | Transactions, constraints and indexed queries | One local database owner; parameterized statements |

Do not add a language merely to demonstrate it. Keep C++ as an upstream dependency unless a measured requirement justifies maintaining a patch. Docker Compose is the primary packaging path on Windows, macOS and Linux, with a simple browser UI served locally. Keep the Rust core able to run independently of that UI. Consumer v1 requires an accessible graphical workflow; a CLI-only internal milestone does not meet that product gate. A thin consumer launcher/helper is a release requirement: it checks prerequisites, applies approved fixed Compose templates, pairs and opens the browser, and exposes start/stop and diagnostics. A full native application shell such as Tauri remains optional.

## 2. Rust

### Model profiles, tasks and ownership

Each agent declares its own task-specific model requirements and may be assigned a different qualified model profile. Keep tasks small, typed and independently verifiable. Classification, extraction, writing and planning may use different profiles; exact calculations remain deterministic tools and may need no model at all. The Rust core resolves each local-model assignment and owns a central memory-aware model pool; there is no cloud fallback. Agents cannot start an unaccounted model process. A pre-provisioned inference container runs a Rust supervisor with a narrow authenticated load/probe/lease/unload/cancel API accepting catalog profile IDs. It launches only the pinned llama-server executable with trusted validated configuration; it accepts no arbitrary executable, command arguments or Docker-engine control.

On constrained devices, retain one model at a time and switch profiles between ready tasks. On larger devices, allow multiple resident models only after actual peak working-set accounting and a conservative reservation pass. Share an identical qualified model instance among agents when beneficial, with separate request contexts and authority. The compiled run fixes each role's allowed ordered fallback profile chain. Record the selected profile on every attempt and re-admit its full resource requirement before escalation. Moving outside that chain requires a revised plan; completed observations replay without choosing a model again.

MVP workflow structure is a static typed DAG with bounded agent subloops. Dynamic subgraph creation is a later capability requiring graph, budget, permission and recovery validation. A scheduler may favor ready tasks whose models are already resident, but it must preserve dependencies, fairness, cancellation priority and resource caps.

### Correctness and interface design

- Use newtypes for run IDs, step IDs, operation IDs, artifact IDs, connector IDs and approved-root IDs. A path string is not an authorization capability.
- Represent durable states and error classes with enums. Map errors to stable protocol codes and separately sanitized human explanations. Do not parse prose errors to decide whether to retry.
- Specify integer overflow behavior. Monetary values cross boundaries as bounded decimal strings or checked minor-unit integers plus currency and scale. Never silently narrow a 64-bit value into a JavaScript number.
- Validate protocol versions, object sizes, nesting depth, collection lengths and identifiers before expensive work. The schema determines which unknown fields are rejected and which extension fields are allowed.
- Use checked transitions: the previous state/version must still match when committing a new state. Commit state, operation identity and durable work intent in the same transaction where possible.
- Use ordinary Result propagation in production paths. Panics must not be a mechanism for rejecting user files. Keep unwrap and expect confined to demonstrably invariant construction or tests and document exceptions.
- Prefer safe Rust. Put unavoidable unsafe code in a small reviewed module with an explicit safety contract, platform tests and fuzz targets. Do not claim that safe Rust protects against malicious external parsers or incorrectly authorized actions.

### Async and cancellation

Keep database waits, decompression, spreadsheet parsing and CPU-heavy work off Tokio executor threads. A task admission semaphore must bound CPU work before dispatch. Tokio documents that a started spawn_blocking task cannot be aborted and that its default blocking pool limit is large; returning from a timeout does not stop that computation. [R1]

Use short bounded blocking jobs or a dedicated worker process. For potentially hostile or long-running parsers, a supervised process provides a termination boundary. Define cancellation as a state transition plus cancellation propagation, then apply a grace period and terminate the process tree if necessary. Do not reuse artifacts from a cancelled attempt until their integrity and completion are established. Stop dispatching new effects immediately; report separately when an effect has already been accepted externally.

Use bounded channels. Size buffers in bytes as well as item counts. Never create one task per spreadsheet row or unbounded task fan-out per agent. Acquire resource reservations in a fixed order; release them on every failure path. Keep user cancellation and status reporting on a responsive control path.

### Persistence and subprocesses

The database owner serializes writes and keeps transactions short. Never await a model response or external connector inside an open SQL transaction. Use separate read connections for bounded queries and a documented busy/retry policy. Data files belong in the artifact store, not large JSON strings in the scheduling tables.

Launch processes through argument arrays, with an absolute verified executable, an allowlisted environment and explicit working directory. Never construct a shell command from model output, file names, email subjects or workflow fields. Read stdout and stderr concurrently with independent byte limits. Protocol messages belong on the protocol stream; diagnostic logs cannot be mixed into it. Close inherited descriptors except the required handles.

### Build discipline

Pin Rust toolchain and dependency lockfile. Document the minimum supported compiler and the upgrade procedure. Run formatting, clippy, unit/property/integration tests and dependency/license review. Prefer reproducible release profiles with debug information retained separately for diagnosis. Enable LTO, allocator changes, CPU-specific flags or aggressive inlining only after a benchmark shows benefit. A build that requires the developer's CPU instruction set is unsuitable as a generic laptop release.

## 3. C++ and llama.cpp integration

Consume a pinned, audited upstream commit or release artifact and record compiler, build flags, enabled accelerators, licenses and binary hashes. Do not silently fetch or compile upstream master during application launch. Keep download/update authorization separate from ordinary workflow execution.

Use the external process boundary initially, avoiding unnecessary Rust/C++ FFI and its ownership/lifetime contracts. An adapter translates the framework's versioned model request into the pinned backend's API. The adapter has contract tests for schemas, termination reasons, tool calls, streamed fragments, malformed responses, cancellation and process death.

Capability negotiation is empirical: qualify each model, quantization, tokenizer/template and backend tuple. llama.cpp documents template-dependent tool calling and model-dependent parallel tool calls; HTTP compatibility alone does not establish semantic compatibility. [R2]

Disable unused server features, remote tool execution, public binding and arbitrary model loading. Credentials and worker file handles must not be inherited by the inference process. Logs default to metadata rather than prompts or generated data. Keep each agent's context separate even when weights are shared.

If first-party C++ code becomes necessary, require RAII ownership, bounded containers, explicit error paths, no unchecked pointer arithmetic, clang-format/clang-tidy, sanitizer builds and fuzzing at parsing boundaries. Maintain an upstream patch ledger with rationale and removal criteria. Financial calculations do not run inside model inference or first-party approximate numeric kernels.

## 4. Python spreadsheet workers

### Interface and packaging

- Ship a locked, tested Python environment or bundled worker. Do not require general users to repair a system Python installation or install packages when opening a workbook.
- Validate each request with strict schemas; reject coercions that turn a string into a number without the declared parsing policy. Pin operation names and versions.
- Accept artifact identifiers or brokered handles. The worker never resolves unrestricted user or model paths itself. Give it only the current job's materialized inbox and output slot, never the entire artifact-store mount. Use one job per slot; revoke access and clear the slot only after the worker/process tree is reaped, quarantining uncertain cleanup.
- Expose a small declarative operation language: select, filter, join, group, aggregate, sort, calculate approved expressions and export. An expression AST must have explicit operations, type rules and complexity limits.
- Do not use eval, exec, pickle from untrusted sources, arbitrary SQL, arbitrary Python plugins, shell execution, remote imports or package installation as an automatic repair mechanism.
- Use type checking, linting, explicit exception classes and tests for locale, encoding, null values and date systems. Do not suppress exceptions and return an apparently successful empty table.

### Numeric semantics

Use Decimal or checked scaled integers for monetary operations. Construct decimals from validated decimal strings, apply an explicit local arithmetic context, reject nonfinite inputs, select a documented rounding rule and record when rounding occurs. Python's documentation shows that constructing Decimal from a float preserves the float's binary approximation; it does not recover the originally intended decimal. [R3]

Specify currency, scale, precision and rounding at the workflow/data-contract level. Different currencies cannot be aggregated without an explicitly sourced conversion operation. Values in ambiguous locales require user resolution or an explicit import profile. Null, empty string, zero and missing column are distinct. Division by zero, overflow, precision loss and unsupported units produce typed errors or explicit exceptions requiring review.

Do not assume Excel numeric cells retain an exact original decimal representation. The importer must disclose normalization and rounding for such cells. For critical totals, compare against independent reference fixtures and preserve the source cell coordinates, input artifact hash and operation version.

### Workbook semantics

openpyxl reads and writes workbook structures but does not evaluate spreadsheet formulas. Its data_only mode exposes stored results; their presence does not prove that they reflect current inputs. [R4] Therefore:

1. Inspect both formulas and values for selected ranges.
2. If a result depends on formulas, use an explicitly supported deterministic recalculation path or reject the calculation with an actionable explanation.
3. Treat a cached-value-only mode as a separately labeled, opt-in workflow policy; it is insufficient for a verified financial result.
4. Preserve original files and create outputs atomically in a new location. Do not promise full-fidelity round-tripping of every Excel feature.
5. Support a narrow documented format subset first. Macros, external links, encrypted files, embedded objects and unsupported formula features are blocked by default.

Later LibreOffice or other recalculation support is an independently sandboxed, versioned adapter with compatibility fixtures; installing an engine is not proof of Excel parity.

### Performance

Use projected lazy scans and vectorized expressions for large tabular files. Avoid Python row loops, repeated full DataFrame conversions and passing whole sheets through JSON. Use streaming only for supported operations and measure actual peak memory; an API named streaming is not a guarantee that every operator has bounded memory.

One global scheduler coordinates inference and worker concurrency. Configure each worker's thread allowance before importing libraries. Polars initializes its thread pool at startup and documents the POLARS_MAX_THREADS override; changing it after initialization does not resize the pool. [R5] Benchmark the cap because manually limiting a library can also lower throughput.

Use bounded process lifetimes, heartbeat deadlines and memory limits. Give each attempt a private temporary directory and clean it after verified completion or recovery. On graceful shutdown, stop admission, finish or cancel bounded work, and record enough state for reconciliation.

## 5. TypeScript and the local browser UI

Use strict TypeScript with strict null checks, exactOptionalPropertyTypes and noUncheckedIndexedAccess; test the actual compiler configuration in CI. TypeScript describes how these options distinguish absent/undefined fields and possible missing indexed values. [R6] Static types do not validate IPC or file input at runtime.

All incoming API or optional native-IPC payloads begin as unknown and pass a runtime validator. Generate bindings from the canonical protocol schema where practical, then run cross-language conformance tests. Dates, decimal values and large identifiers retain their canonical string representation.

The UI requests bounded operations from Rust; it does not execute local tools, read arbitrary files, keep email credentials or decide authorization. Authenticate the local session and validate Host and Origin, CSRF tokens where applicable, method, content type and payload size. Bind published ports explicitly to loopback; do not enable wildcard CORS. Reject DNS-rebinding hostnames and remote origins. Store session secrets outside localStorage where an authenticated HttpOnly same-site cookie is appropriate; design first-run pairing so an arbitrary webpage cannot seize an uninitialized service.

A user must be able to choose automatic model recommendation or inspect a guided model list. Both routes display the device/VM constraints, download size, license, task qualification and expected limits before installation. The recommendation is a tested compatibility decision, not a model-generated opinion.

Optional full native shell: if Tauri is added later, restrict commands per window and review the effective union of capabilities. Tauri documents that overlapping capabilities combine permissions. [R7] This is an IPC layer, not a replacement for worker sandboxing.

Render model output as untrusted text or sanitized, limited Markdown. Disable raw HTML, remote resource loads and executable links. Use a restrictive content-security policy and bundled assets with no CDN dependency. Keep the UI useful in strict offline mode. An optional native shell must not embed remote pages in a privileged webview.

Virtualize large tables, stream summaries, batch progress events and cap log history. Provide keyboard access, visible focus, screen-reader labels, reduced motion, high contrast, cancellable operations and clear unknown/error states. Do not call an SMTP-accepted message delivered.

## 6. Docker and process isolation

Pin Compose compatibility and image digests. Ship multi-architecture images only after native tests on each advertised architecture. Run services as non-root, use rootless engine mode where it is supported and verified, drop unnecessary capabilities, set no-new-privileges, read-only root filesystems, bounded tmpfs, process and memory limits, and narrow mounts. Compose documents these mechanisms, but the project must test their effective behavior. [R9]

Never expose the Docker socket, use_api_socket, privileged mode, broad host mounts or the host network to the UI, core or workers. Docker documents that daemon control can grant powerful host access. [R10] The first release uses a pre-provisioned worker pool and bounded brokered requests. The required thin trusted host launcher may provision workers from signed fixed templates; it cannot accept arbitrary container specifications from a model or web request.

The no-network parser worker can communicate through a narrowly scoped local IPC or artifact-spool boundary. Do not give it the network merely because HTTP is convenient. Strict offline forbids off-device application egress while permitting authenticated local IPC and the necessary private Compose networking. A parser worker may use the stricter network-none policy. Connector and model-download off-device egress are separate explicit modes, blocked in strict offline. Containers package the system; they are only one part of the sandbox assurance.

## 7. SQL and cross-language contracts

Use parameterized SQL, foreign keys, constraints, schema versioning and migration fixtures. Keep the control database on supported local storage: SQLite WAL has one writer at a time and is not supported over network filesystems. [R8] External drives for models do not imply that a live WAL database may reside on a network share.

All messages have protocol version, request ID, operation, bounded payload, deadline and cancellation identity. All effects include a durable logical-operation key. Authorization binds to that operation and its canonical payload, not to a transient transport attempt; a proved pre-submission retry may reuse it while its scope and expiry remain valid. UNKNOWN submission outcomes are never automatically retried. For the MVP SMTP adapter, every recipient must be accepted at RCPT before DATA begins; any rejection aborts the whole attempt, with no partial send. Remote SMTP requires verified TLS with no plaintext downgrade. Plaintext is permitted only for an explicitly local test sink. Artifacts include hash, media type, schema version, provenance and size. Inputs and outputs need separate validation; successful parsing never grants permission.

Stable contracts specify UTF-8 handling, Unicode normalization policy, timezone interpretation, numeric bounds, sorting and tie-breaking, null semantics and canonical hashing. Do not hash arbitrary language-native object serialization to bind approval; use a specified canonical encoding.

## Sources

All sources accessed 2026-12-03. These sources support library/platform behavior; the framework rules above are design proposals.

- R1: Tokio spawn_blocking: https://docs.rs/tokio/latest/tokio/task/fn.spawn_blocking.html
- R2: llama.cpp function calling: https://github.com/ggml-org/llama.cpp/blob/master/docs/function-calling.md
- R3: Python decimal: https://docs.python.org/3/library/decimal.html
- R4: openpyxl formulas and loading: https://openpyxl.readthedocs.io/en/3.0/usage.html and https://openpyxl.readthedocs.io/en/stable/tutorial.html
- R5: Polars thread pool: https://docs.pola.rs/py-polars/html/reference/api/polars.thread_pool_size.html
- R6: TypeScript configuration: https://www.typescriptlang.org/tsconfig/exactOptionalPropertyTypes.html and https://www.typescriptlang.org/tsconfig/noUncheckedIndexedAccess.html
- R7: Tauri capabilities: https://v2.tauri.app/security/capabilities/
- R8: SQLite WAL: https://www.sqlite.org/wal.html

- R9: Compose container controls: https://docs.docker.com/reference/compose-file/container-spec/
- R10: Docker daemon security: https://docs.docker.com/engine/security/
