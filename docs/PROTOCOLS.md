# Runtime and workflow protocols

**Status:** proposed v0 contracts. The JSON examples and specification harness exercise a small subset; they are not an implemented wire protocol or security boundary.

## 1. Versioning

Every persisted object and API envelope carries `schema_version`. A workflow has a stable ID, a monotonically increasing user revision, and a content digest. Models, prompts, tools, calculation policies, and application builds have independent revisions. Compile each role's ordered allowed model-profile/fallback set into the run identity, with exact revisions and limits. Record the selected profile for every attempt and recheck resource admission on escalation. An existing run remains tied to that approved set; adding a profile or migrating a run is an explicit revised-plan operation with a compatibility check.

Public errors use a code, a user-readable message, a retry classification, and a correlation ID. Stack traces and private payloads are excluded from the normal UI. Unknown fields are rejected where they could grant authority; forward-compatible extension fields live in an explicitly namespaced object.

## 2. Workflow definition

Required fields are `schema_version`, `id`, `network_mode`, `limits`, and `nodes`. Nodes have unique IDs, a kind, dependencies, declared tool or agent role, and input/output contracts. The compiler rejects cycles, dangling dependencies, conflicting node IDs, impossible capability requirements, and connector operations in strict-offline mode.

Supported initial kinds:

| Kind | Behavior | Source of truth |
| --- | --- | --- |
| `tool` | One validated deterministic operation; retry depends on effect class. | Tool result and resulting artifact. |
| `agent` | Bounded model/tool loop with declared role and schema. | Recorded observations and validated output. |
| `approval` | Pause and request a human decision on a frozen proposal. | Authenticated approval record. |
| `connector` | External operation through a named authorized connector. | Connector-specific effect record. |

The MVP uses static graphs and bounded agent nodes. Later, an agent may propose a subgraph but cannot create active nodes directly. That extension requires the same compiler, capability intersection, resource admission, and review as a user-authored graph. No future nested graph may exceed the parent budget; arbitrary recursion remains prohibited until an independently reviewed design exists.

## 3. Run events and worker ownership

Use an append-only per-run sequence with a transactional materialized projection. An event includes `run_id`, `sequence`, `event_id`, `schema_version`, `recorded_at`, `step_id` when relevant, `attempt_id`, and `payload_ref`. A unique `(run_id, sequence)` constraint orders the log, and an idempotency key prevents re-applying the same command. Clock timestamps help diagnostics; sequence and state versions determine order.

Suggested event families: `RunCreated`, `StepPrepared`, `StepLeased`, `ModelOutputRecorded`, `ToolResultRecorded`, `StepCommitted`, `ApprovalRequested`, `ApprovalGranted`, `ApprovalRejected`, `EffectPrepared`, `EffectSubmissionStarted`, `EffectAccepted`, `EffectUnknown`, `RunPaused`, `RunCancelled`, and `RunCompleted`.

A worker lease has an expiry and a monotonically increasing fencing token. The runtime rejects commits from stale tokens. Use a single-machine scheduler first, with persisted queue state and bounded concurrency. A lost lease does not imply that an external request was never sent; external effect reconciliation is a separate protocol.

The recorded sales fixture and bundled-demo dispatcher acquire their run leases in the SQLite transaction that records execution start. The compiled workflow timeout bounds the lease and the worker wait. A step or terminal commit verifies the current generation and deadline. After a restart, the exclusive journal owner retires abandoned leases and leaves unclaimed demos queued. [Journal decision](adrs/ADR-004.md)

The paired API exposes retry eligibility and the parent ID in run history. A same-origin `POST /api/runs/{id}/retry` requires an idempotency key and an active bundled-demo dispatcher. It queues a new run when the interrupted source still matches the approved bundled inputs and has no follow-up. The key remains bound to the accepted retry. Its response carries the new run ID. [Journal decision](adrs/ADR-004.md)

## 4. Tool invocation

The runtime issues `call_id`, `run_id`, `step_id`, `attempt_id`, `tool_id`, `tool_version`, validated `arguments`, `input_artifact_refs`, `capability_ref`, `deadline`, `resource_budget`, and, for effects, a durable `operation_key`. The model supplies only the allowed tool name and arguments; identity, capability, budget, and operation keys are runtime-owned.

The worker returns `call_id`, status, typed result or artifact references, provenance, resource usage, and a classified error. Output and diagnostic bytes have explicit bounds. A malformed result is a failed tool call, not an instruction to execute more code. Cancellation is cooperative first, followed by a bounded forced termination of the isolated worker if necessary. Forced termination of an effectful connector is classified according to whether submission may have occurred.

Initial data-worker transport is a versioned internal request/response protocol, with authentication and service isolation. For subprocess workers, a length-bounded JSON-lines framing is acceptable if both directions cap message sizes and reserve stdout for protocol messages. Large data travels by artifact reference, never by embedding megabytes of rows in JSON messages. Before dispatch, the trusted runtime materializes only authorized input artifacts into the selected pre-provisioned worker slot's inbox. The worker can write only its outbox and bounded scratch; it cannot enumerate the global artifact store. One job owns each slot until its process is reaped and input/output access is revoked and cleaned. IPC choice is internal and can change behind the adapter.

For the synthetic sales worker preview, the launcher creates a fresh mode 0700 directory. The trusted caller owns the mode 0600 socket and the worker sees the directory through a read-only mount. After the worker connects, the caller writes a version 1 frame and half-closes its write side. The worker sends one response frame and closes the connection. The caller removes the socket and may publish only a validated result. A timed-out or killed worker must be reaped and its slot discarded by the launcher.

For a browser import, Rust sends `sales.csv.v1\n` or `sales.xlsx.v1\n` followed by up to 1 MiB of selected bytes over a separate private launcher socket, then half-closes the connection. The launcher replies with `ok\n` and a verified JSON summary, `rejected\n`, `low_memory\n`, or `unavailable\n`, then closes the connection. A low-memory reply records a refusal before data worker provisioning. An unavailable reply disables new imports for the session. The upload protocol carries no filename, host path, command or network destination.

The paired loopback API advertises import support as `enabled` at `GET /api/sales-import` and returns the most recent receipt ID as `latest` when present. Use `POST /api/sales-import/csv` or `POST /api/sales-import/xlsx` with an `application/octet-stream` body of 1 to 1,048,576 bytes, its exact `Content-Length`, and a 32-character lowercase hexadecimal `Idempotency-Key`. An accepted request returns HTTP 202 with the key as `id`. Retrieve the outcome with `GET /api/sales-import/<id>`. Its `status` is `running`, `interrupted`, `rejected`, `low_memory`, `unavailable`, or `complete` with a verified `summary`. After a `low_memory` receipt, the paired session accepts a fresh upload. An `unavailable` receipt includes `retry_allowed: true` when a restarted launcher can accept a new import.

The API binds the latest receipt to the request key, upload format and source digest. An identical retry of a terminal request in an available session returns the existing receipt ID. A different snapshot under an existing key or a submission while the worker is busy returns HTTP 409. An unknown or replaced receipt returns HTTP 404.

A complete receipt includes `report` as plain text rendered by Rust from the same verified summary. It includes the exact total, row count, source digest, CSV line or worksheet row range, calculation contract, and source headings. The renderer uses the stored summary when reopening a retained receipt.

A complete receipt also includes `draft` with `state` set to `DRAFT`, `subject` set to `Sales summary`, and `body` equal to `report`. Rust prepares the unaddressed draft from the verified summary when the paired session reads the receipt. Recipient selection happens in the user's email application.

The trusted Linux launcher recovers its single Docker worker before starting a new import session in the same private state directory. The lease binds the slot to its Docker engine, container identity and read-only mount. When the user supplies `--state-dir`, the journal commits admission before dispatch and stores the verified summary with its SHA-256 digest. Reopening the journal marks an unfinished receipt `interrupted`. A paired client can read the latest retained result. Each new accepted upload replaces the receipt, and source bytes are processed in memory. [Local isolation decision](adrs/ADR-011.md) · [Journal decision](adrs/ADR-004.md)

The version 1 `sales.summarize` frame accepts a CSV snapshot. A summary for canonical headings in canonical order uses `synthetic-sales-csv-v1`. With recognized aliases or a different column order, it uses `synthetic-sales-csv-v2` and includes `source_columns` with keys `order_id`, `currency`, and `amount` and their original headings as values. Before accepting a live summary, Rust checks the declared headings against the shared policy and the selected bytes. [Header policy](../tools/sales-header-evidence-v1.json)

Live CSV verification checks the row count, unique order IDs, MXN currency, and the total recomputed from the selected bytes. Amounts use canonical decimals with up to two fractional digits. Each row and the final total must fit in signed 64-bit cents.

The version 1 `sales.summarize_xlsx` fixture operation accepts a workbook snapshot up to 1 MiB after the header. The response records the snapshot SHA-256, the `Sales` worksheet, source row numbers, and the exact MXN total under `synthetic-sales-xlsx-v1`. Formula cells with cached values fail the operation.

## 5. Capability records

A capability binds a principal, workflow/run scope, allowed tool IDs, input artifact IDs or root grants, output directory, network destinations, expiration, and resource ceilings. Capabilities cannot be expanded by untrusted strings. At execution, intersect run permissions, tool permissions, user policy, and connector policy; denial in any layer denies the operation.

File access uses granted roots or immutable imports. Native root operations must resist traversal, symlink escape, and time-of-check/time-of-use races; the production implementation needs descriptor/handle-based access or an equivalently verified platform design. A Python `resolve()` check in a prototype is insufficient evidence of that invariant. Container mounts are an additional boundary, not the complete path policy.

## 6. Artifacts and table contracts

An artifact record contains a digest, byte length, content type, logical schema, producer revision, parent input hashes, creation time, and access scope. Hashes are validated at consumption. Relative references stay under the configured artifact root; user-facing names are metadata and are not concatenated into unrestricted filesystem paths.

Typed tables distinguish text, signed integers, exact decimals, booleans, dates, timestamps, and nulls. Amounts use an explicit currency and scale. Date parsing has a declared locale and time zone. Joins declare one-to-one, one-to-many, or many-to-many expectation and reject unexpected multiplication. Schema inference produces a proposal to confirm; it is not silently authoritative for ambiguous financial data.

For the initial exact-money reference function, input amounts are canonical decimal strings, at most six fractional places, and converted to integer minor units. Each input and the final total must fit signed 64-bit units. Accumulation uses Python's arbitrary-precision integer in the test harness; Rust implementation must choose and test a sufficiently wide checked accumulator or an exact decimal representation with a documented row bound. No implicit currency conversion, rounding, exponent notation, locale separator interpretation, or floating-point coercion is allowed in this reference contract.

## 7. Approval and email protocol

Freeze MIME bytes and the SMTP envelope before approval. The digest includes exact message bytes, envelope sender and recipients, attachment digests, source-artifact digests, workflow revision, connector identity, and relevant policy version. A server-generated approval identifies the approver, digest, scope, expiry, and single logical operation it authorizes. Claiming that operation is atomic; attempts are subordinate records. Proven pre-submission retries may continue the same authorized operation while scope and expiry remain valid. UNKNOWN outcomes cannot reuse it automatically, and another logical send requires new authorization. Any material message change invalidates it. Saved policy authorization uses the same binding but records the policy as its authority and rechecks conditions at execution.

Email outbox states:

```mermaid
stateDiagram-v2
    [*] --> DRAFT
    DRAFT --> APPROVED: valid authorization
    APPROVED --> SENDING: durable submission intent
    SENDING --> ACCEPTED: positive server acceptance
    SENDING --> APPROVED: proven pre-submission failure
    SENDING --> FAILED: definitive rejection
    SENDING --> UNKNOWN: acceptance may have occurred
    UNKNOWN --> ACCEPTED: verified reconciliation
    UNKNOWN --> DRAFT: explicit duplicate-risk retry decision
    DRAFT --> CANCELLED: cancel
    APPROVED --> CANCELLED: cancel
```

The `UNKNOWN → DRAFT` path requires an authenticated user decision and new approval; the small reference state machine models the state transition but cannot authenticate the caller. A stable Message-ID aids correlation and is not a universal SMTP deduplication key. A positive SMTP response means acceptance of responsibility, not proof of recipient inbox delivery [S07]. The UI must not offer automatic retry when a send may already have been accepted.

For the initial remote connector, every envelope recipient must receive an acceptable RCPT response before transmitting DATA. Otherwise abort the transaction and report the rejected recipients without submitting content. Later partial-send support would require recipient-level durable outcomes and separately authorized follow-up operations. Off-device email requires certificate-verified TLS with no opportunistic plaintext downgrade. Plaintext sinks are test-only local destinations and must be impossible to configure accidentally for remote delivery.

## 8. Local inference adapter

The internal interface declares capabilities: supported schema/grammar constraints, tool-call representation, context limits, streaming, cancellation, token accounting, embeddings, and multimodal support where applicable. A pre-provisioned supervisor exposes authenticated `load_profile`, `probe_profile`, `acquire_lease`, `release_lease`, `cancel_request`, and `unload_idle_profile` commands. Inputs are approved profile IDs and bounded options, never arbitrary binary paths or shell arguments. The supervisor owns pinned child processes inside the inference boundary; the application has no Docker-engine authority. Compatibility with an OpenAI-shaped endpoint is only a transport convenience; do not assume feature parity between engines or models.

A request binds the model artifact hash, backend build, chat-template hash, prompt revision, input artifact/observation selection, sampling settings, context/output budgets, and request ID. Response parsing is strict. Tool calls always pass the normal tool validator. Store the raw response only under the configured sensitive-trace policy; persist the validated decision needed for recovery.

## 9. API and UI

Initial API concepts: list templates, inspect hardware, recommend models, approve a download, import files, preview a plan, create a run, stream run events, cancel, review artifacts, approve an effect, inspect history, and export/delete data. Idempotency keys are required for create/approve/submission commands. The UI uses typed clients generated or checked against the same schema as the backend, with runtime validation at trust boundaries.

Paired `GET /api/setup` returns `report` with the launcher's startup checks, or null for a regular preview. Version 1 reports contain `storage` and `docker` checks. A `passed` check contains `details`. Storage reports `available_bytes`, and Docker reports `engine_version`, `engine_memory_bytes`, and `required_container_memory_bytes`. A `blocked` check contains an `action` describing how to proceed. The launcher supplies the report on a private startup pipe with an 8 KiB input limit.

When the service watches the launcher pipe for shutdown, the setup report has a four-byte unsigned big-endian length followed by that many JSON bytes. The service checks the length before reading the report, then leaves the pipe open to detect the launcher's exit.

In setup mode the response also includes the service's `hardware` snapshot and pinned `evaluation_candidates`. Hardware contains the OS, architecture, and the same process-visible memory observations as `hardware_probe`. The catalog entries carry their pinned artifact identities and candidate status. The service attaches both fields alongside the version 1 launcher report.

The optional `evaluation_recommendation` field describes the pinned Linux CPU evaluation. A `recommended` status includes its `candidate_id` and `estimated_memory_bytes`. An `unavailable` status includes an `unsupported_platform`, `unknown_memory`, `insufficient_memory`, or `insufficient_storage` reason. The browser displays a separate recommendation to use the built-in workflows for the example tasks and sales summaries.

The setup report can include a `model_storage` check. Its public details contain the local `directory` and startup `available_bytes`. The interpreter, launcher, source paths, and directory identity travel only on the trusted startup pipe.

Paired `GET /api/model-downloads/{candidate_id}` returns `status`, `received_bytes`, and `size_bytes`. A bodyless same-origin `POST` to that path starts or resumes the pinned artifact. A `POST` to the same path with `/pause` requests a pause. A conflicting operation receives HTTP 409. Only a setup session with model storage enabled accepts these operations. A transfer has a 30-minute total deadline and preserves the resumable file when paused or interrupted. A saved file discovered on startup needs verification before the service reports `verified`.

A localhost session is authenticated. Approval requests require CSRF protection and exact operation binding. Render model/document content without arbitrary HTML or script execution. Never turn a model-generated URL into an automatic external navigation or connector call.
