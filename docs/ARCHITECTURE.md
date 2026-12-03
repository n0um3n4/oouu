# Architecture

## 1. Design position

Use one durable local runtime to coordinate multiple logical agents and deterministic tools. Each agent has a task-qualified model profile, so a narrow specialist can use a smaller model than a general planner. Logical separation does not require separate copies of identical model weights. A central model pool controls all residency: constrained machines load different specialists serially, while larger machines may keep a measured compatible set resident. Independent tool work also consumes the same global resource budget.

Compose packages the application reproducibly. The consumer-facing surface is a localhost browser interface served by the Rust service. Python and model runtimes are supplied in images or a qualified host-inference package; users do not install a development environment. A future native shell can improve launching and OS integration without changing the workflow protocol.

```mermaid
flowchart TD
    UI["Local browser UI"] --> Core["Rust API and workflow runtime"]
    Core --> DB["SQLite state and event journal"]
    Core --> Store["Local immutable artifacts"]
    Core --> Policy["Capability and resource checks"]
    Policy --> Infer["Memory-aware local model pool"]
    Policy --> Worker["Isolated data worker"]
    Policy --> Outbox["Reviewed email outbox"]
    Worker --> Store
    Outbox --> Mail["Authorized mail connector"]
```

The downloader is deliberately outside the workflow data path. It can fetch approved model artifacts but cannot read imported user documents. Likewise, the mail connector receives a prepared authorized message rather than a general filesystem view.

## 2. Components and boundaries

| Component | Language / storage | Responsibility and authority |
| --- | --- | --- |
| `core` | Rust | Compile workflow definitions; schedule steps; persist events; enforce capability, time, and resource limits. |
| `api` | Rust, suggested Axum/Tokio | Serve static UI and authenticated local API; validate schemas; stream progress. |
| `model-manager` | Rust | Catalog qualification, hardware admission, download requests, verified cache, process lifecycle; no document access for the downloader. |
| `llama-adapter` / inference supervisor | Rust + pinned upstream C++ server | Manage approved model processes inside a pre-provisioned inference container; expose narrow authenticated lifecycle/inference operations. |
| `data-worker` | Python | Approved tabular operations, typed serialization, XLSX import/export subset, no network. |
| `outbox` | Rust | Freeze messages, bind approval, record submission attempts, reconcile ambiguous outcomes. |
| `ui` | TypeScript | Accessible templates, workflow connections, model recommendations, previews, progress and history. |
| State database | SQLite WAL | Runs, attempts, capabilities, approvals, outbox, schema migrations, artifact references. |
| Artifact store | Local content-addressed files | Input snapshots, typed tables, computed results, reports, prepared messages. |

Avoid an additional backend language and message broker until local measurements justify them. There is no Redis, Kubernetes, PostgreSQL, or distributed agent mesh in the first product. SQLite WAL has a single writer and is not suitable on network filesystems; use a bounded writer actor and short transactions [S04].

## 3. Deployment modes

### Portable CPU mode — first qualification target

Compose starts the Rust service/UI, a pinned CPU inference image, and pre-provisioned data workers. Only the UI/API is published, and only on host loopback. The database and artifact store use named local volumes; sources are imported or specifically mounted read-only. Model files can be placed on an explicitly selected local/external drive, while the active database remains on a reliable local filesystem.

Images run without privilege, with dropped capabilities, restricted mounts, resource limits, and no Docker socket. Workers that parse documents have no outbound network. Each pre-provisioned worker slot has a dedicated inbox/outbox, populated only with the current job's authorized inputs; it never mounts the full artifact store. One job owns a slot at a time. Reap the previous job, clear/revoke its staging area, and verify cleanup before reuse. The trusted runtime publishes validated outputs to the artifact store. A network-enabled downloader gets a separate bounded role and storage path. Email is a separate explicitly configured connector. A single flat shared network and shared home-directory mount are not acceptable release defaults.

Inside the pre-provisioned inference container, a Rust supervisor starts and stops the pinned llama.cpp executable through a narrow authenticated API: load approved profile, probe, acquire/release an active-use lease, cancel, and unload only when idle. It accepts catalog/profile IDs and bounded settings, never executable paths or shell arguments from an agent. This provides model-pool lifecycle control without Docker-engine access. The whole container and its child processes remain under the configured global resource ceiling; supervisor crash/restart is explicitly tested.

### Optional accelerated inference

Linux GPU and Windows/WSL routes require their own supported driver/adapter matrix. On macOS, a Linux inference container must not be assumed to access Metal. A qualified native inference bridge or Docker Model Runner can be an optional adapter, behind the same local inference contract and security checks. Docker documents that Model Runner uses host engines on macOS/Windows; its authentication and networking behavior require additional qualification [S09].

Do not enable a host bridge by binding an unauthenticated model server to the LAN. The bridge must have restricted reachability, authentication, token rotation, bounded requests, and a tested privacy boundary. If this cannot be achieved on a platform, retain the CPU mode and disclose its limitations. Strict-offline mode only accepts adapters demonstrated to make no unsolicited network requests.

### Consumer launcher

The launcher checks Docker availability, supported versions, virtualization, available disk, VM allocation, port availability, and image digests; then starts the application and opens the local UI. It does not silently install privileged system components. Users see a guided remedy when a prerequisite is missing. Folder sharing and removable-drive permissions are explicit. Consumer release requires verified scripts/launchers per OS; this blueprint does not include working product launchers.

## 4. Control flow and agent collaboration

The MVP workflow compiler validates a static DAG whose nodes are deterministic tools, bounded agents, human gates, or connectors. A bounded agent node can execute a limited tool-selection loop inside its declared capabilities. Model-proposed dynamic subgraphs are deferred until separate compiler, budgeting, recovery, and UI acceptance gates exist. An agent never edits the active workflow graph directly.

Each agent descriptor includes role, prompt revision, an ordered approved model-profile/fallback set, input/output schemas, permitted tools, maximum turns, deadlines, and context budget. Compile that immutable set into the run identity, record the selected profile on every attempt, and re-admit resources before escalation. A model outside the set requires an explicitly revised plan. Agents communicate through typed artifacts and events. A large table is stored once; downstream agents receive schema, relevant summaries, provenance, and bounded samples rather than a copied workbook in every prompt.

Typical roles are an analyst that maps column meanings, a reviewer that surfaces ambiguity, and a writer that drafts a report. Discovery, arithmetic, checksums, policy checks, and email submission are deterministic tools. A second model's agreement is advisory and is never treated as proof that a calculation or authorization is correct.

## 5. Durable execution

Run states: `queued`, `running`, `waiting_for_approval`, `paused`, `succeeded`, `failed`, `cancelled`. Step attempts additionally distinguish `prepared`, `started`, `committed`, and `unknown_effect` where external mutation is involved.

For each step, persist the workflow/version digest, input artifact hashes, model/tool revisions, resource reservation, and attempt identity. Record model outputs and tool observations before committing the next decision. A single transaction applies the event and its derived materialized state. Use optimistic version checks and leases/fencing for worker ownership. Leases prevent concurrent step owners; they do not prove an external side effect did not happen.

On restart, inspect committed events and expired attempts. Safe deterministic steps may retry. External operations with an uncertain outcome require connector-specific reconciliation. Never rerun a model to reconstruct a committed decision; replay uses recorded observations. Resuming a long approval wait revalidates authorization and source freshness. SQLite `synchronous=FULL` is the proposed default for approvals and outbox records; any relaxation requires measured benefit and explicit durability tradeoffs [S04].

## 6. Artifact protocol and data integrity

Artifacts are immutable, content-addressed, versioned, and scoped to a run. Persist bytes atomically on the same filesystem, flush as required, then commit the database reference. Handle orphan blobs and missing referenced blobs through a recovery/garbage-collection procedure. Store checksums, MIME type, logical schema, producer, source provenance, and sensitivity classification.

A content hash detects changes; it is not encryption or authorization. Source provenance records the imported file digest, worksheet/table, selected columns/ranges, parsing policy, calculation plan, and tool version. Excel formatting and formulas are not preserved unless the supported export contract explicitly says so. Copy-on-write output protects originals; deliberate overwrite is a separate reviewed operation.

## 7. Model lifecycle and resource admission

Catalog candidates contain provenance, license references, immutable upstream revision, byte size, required files, hashes, format, quantization, compatible chat template, backend build, and measured capability results. User-facing profiles map tasks to qualified candidates rather than to a permanent hard-coded 'best model'.

Before loading, budget all resident weights, per-request KV cache, compute buffers, inference slots, data workers, application/UI overhead, and OS/VM headroom. Measure both host and container constraints. A 16 GB laptop can expose substantially less memory to Docker. Hold global reservations while models are resident; evict only when no active request requires them. Identical artifacts can share weight residency while each active context still consumes its own state. Switching model, quantization, template, or backend invalidates the relevant qualification cache.

The scheduler selects ready DAG nodes using dependency correctness first, then fairness, memory admission, and model affinity to avoid unnecessary reloads. It never reorders dependent work merely to improve cache hits. Compare three measured policies: one shared model, serial small specialists, and a bounded resident specialist set. Retain the simplest policy that meets quality and responsiveness targets. Task decomposition is accepted when its end-to-end accuracy and latency improve; smaller prompts and smaller models are hypotheses to test, not automatic gains.

No model is auto-promoted solely because it fits in RAM or produces syntactically valid JSON. Run task-specific conformance tests for tool selection, argument validity, abstention, evidence use, and instruction boundaries. Capability failures lead to a previously qualified simpler template/configuration, a different qualified local model, or an explicit unsupported result—not a hidden hosted model. Reduced context or concurrency must remain a qualified configuration; required evidence is never silently truncated to fit.

## 8. Security and local UI

Publishing a port on localhost does not remove the need for authentication. The supported consumer launcher establishes a single-user session; the advanced manual-Compose path uses a local one-time setup token and documented login. Apply CSRF protection, exact Origin/Host validation, constrained CORS, WebSocket origin checks, and no remote scripts. Prevent DNS-rebinding and cross-origin requests from causing local file access or email submission. Render retrieved documents and model output as untrusted content.

The backend derives identity, root grants, and connector rights from trusted state, never model arguments. Bind every tool invocation to a run capability. An input file can contain arbitrary prompt text without gaining authority. Docker/container isolation supports containment but is not a complete authorization model; third-party tools remain deferred until sandbox conformance passes.

## 9. Storage, secrets, and portability

Use a private local state volume with an export/backup mechanism. Maintain model storage separately from mutable app state. Removable model storage can pause model loading; removable active databases are unsupported in the first release. Do not store a WAL database on SMB/NFS or assume cloud-sync folders preserve its semantics.

For the container-first MVP, secrets use an encrypted local vault unlocked by a user passphrase, with unlocked keys held only in the needed processes. OS-keychain integration is an optional qualified native helper; Docker Compose secrets alone are not a promise of encrypted-at-rest storage. Retention and backup policies explain that deleting a logical record does not erase all backups or guarantee physical media erasure.

## 10. Architecture validation gates

Before adding scope, demonstrate: a real local model completes the bounded synthetic workflow; exact calculations match independently checked expected results; strict-offline mode is observed at the network boundary; worker crashes recover; ambiguous sends stay unsent/unknown without automatic duplication; UI and backend enforce the same authorization; and the baseline performs acceptably on named 8/16/32 GB hardware lanes. No performance or platform claim in this document is a measured result.

Source references are indexed in [SOURCES.md](SOURCES.md). Detailed protocols and alternatives are recorded in [PROTOCOLS.md](PROTOCOLS.md), [RFCs](rfcs/README.md), and [ADRs](adrs/README.md).
