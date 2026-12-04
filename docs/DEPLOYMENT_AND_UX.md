# Docker deployment, consumer interface, and automatic model selection

**Status:** Proposed implementation design, updated 2026-12-03.\
**User direction:** Docker across macOS, Linux, and Windows; a simple interface for running tasks and connecting agents; automatic model choice with understandable alternatives; optional different smaller local models per agent within RAM limits.\
**Delivery boundary:** This document describes the intended product. Any Compose files or interface examples in the blueprint are scaffolding, not a completed consumer application.

## 1. Decision

Use **Docker Compose for the application services and a loopback browser interface**. Serve the built UI from the Rust application so an extra frontend server is unnecessary in normal use. Package Python spreadsheet dependencies inside versioned worker images. Keep local state in persistent volumes and mount only explicitly selected input/output locations.

The [Linux fixture preview](../deploy/compose.preview.yaml) uses a temporary project with two offline services and a private Unix socket. The Rust service owns the journal and artifact directory. The worker has read-only access to the socket directory. The check starts a fresh Rust container to replay the completed synthetic preview. [Recorded Linux check](../quality/linux-compose-preview-smoke.json)

Use a pinned llama.cpp CPU container as the portable inference baseline. Provide separately qualified adapters for Docker Model Runner and an explicitly configured native host inference service. That allows Apple Silicon acceleration and other host-specific capabilities without pretending all container backends have identical hardware access.

The normal consumer distribution requires a supported thin launcher/setup helper to check prerequisites, establish the authenticated local session, start/stop the Compose project, manage approved folder grants, and open the browser. It is not an agent tool and must not expose arbitrary container management through the web UI. A native UI shell such as Tauri remains optional; advanced users may use the separately documented manual Compose setup. Consumer betas may qualify a subset of the intended Windows/macOS/Linux v1 matrix and must publish that subset.

### Official platform facts

Docker Desktop includes Compose and is available for Mac, Windows, and Linux; Linux can also use Docker Engine plus the Compose plugin. [D-S01](https://docs.docker.com/compose/install/)

Docker Model Runner documents Apple Silicon Metal and Windows/Linux acceleration options. Its inference engines run outside containers on macOS and Windows. A generic Linux container on a Mac must therefore not be assumed to receive native Metal access. [D-S02](https://docs.docker.com/ai/model-runner/), [D-S03](https://docs.docker.com/ai/model-runner/inference-engines/)

Docker Desktop's VM has its own resource allocation; the documented memory default is 50% of host RAM on Mac, Linux Desktop, and Windows Hyper-V. WSL2 resource controls follow a different path. These are configurable limits, not a universal fixed overhead. [D-S04](https://docs.docker.com/desktop/settings-and-maintenance/settings/)

Docker Desktop installation includes acceptance of its subscription terms. Docker currently lists personal use, education, non-commercial open source, and qualifying small businesses in its free tier, with paid requirements for certain other uses. The setup page should link the current terms rather than claim that Docker Desktop is free for everyone. Docker Engine and the framework have their own licensing. [D-S05](https://docs.docker.com/subscription-billing/desktop-license/)

## 2. Deployment profiles

| Profile | Intended use | Qualification requirements |
| --- | --- | --- |
| `cpu` | Default cross-platform path: app, tools, and llama.cpp in Linux containers | Native amd64/arm64 images, tested CPU features, RAM and thread budgets, startup/recovery tests, complete offline run after installation. |
| `dmr` | Optional integration with a supported Docker Model Runner installation | Supported version/backend, API and privacy audit, exact model artifact identity, cancellation semantics, memory accounting across VM and host. |
| `host-inference` | Optional local native llama.cpp service, particularly useful for platform-specific acceleration | Verified local endpoint, authenticated or protected bridge, compatible protocol/template behavior, local-only routing, reproducible version and launch configuration. |
| `gpu-linux` | Optional Linux GPU container configuration | Supported driver/runtime combination, explicit device access, memory measurement, CPU fallback policy, hardware CI. |

Profiles must not silently activate cloud inference. A failure in `cpu`, `dmr`, or `host-inference` returns an actionable local error or offers another already available local profile.

Do not force optional Compose `models` syntax into the minimum baseline. Docker documents it as a supported integration route where the platform implements Compose models; maintain a versioned compatibility gate and profile for that feature. [D-S06](https://docs.docker.com/ai/compose/models-and-compose/)

### Runtime topology

```mermaid
flowchart TD
    U["Browser on this computer"] --> A["Rust application and UI"]
    A --> S["Durable state and artifacts"]
    A --> W["Isolated spreadsheet workers"]
    A --> G["Local inference adapter"]
    G --> C["CPU container"]
    G --> H["Qualified host or DMR backend"]
    A --> E["Authorized email connector"]
```

This graph describes boundaries, not permission inheritance. A connector receives only its own capabilities and job inputs. Access to the application does not imply unrestricted access to the host, Docker daemon, email account, or inference administration API.

## 3. Installation and launch flow

1. The user downloads a versioned framework release with checksums/signatures and supported-platform notes.
2. The consumer launcher checks the **local** Docker context, compatible Docker/Compose version, CPU architecture, virtualization availability, host and VM limits, disk space, and writable state location; it establishes the installation session. The advanced manual route must document the equivalent preflight and authentication steps.
3. Missing Docker is explained with a link to the appropriate official installer. The framework does not invisibly install privileged system components or accept third-party terms for the user.
4. The setup process pulls only pinned application images, then opens the local interface.
5. The user uploads an initial file or authorizes a workspace folder through setup, and sees what the application may read or write. A browser picker alone does not create a Docker bind mount.
6. The app proposes qualified models for the workflow's roles and a memory-aware residency plan, shows combined download bytes, location, and peak-memory estimate, and obtains the user's decision before the first large download or gated-license step.
7. The app verifies each downloaded artifact and runs bounded local compatibility probes, including the planned resident set and model-switch transitions where applicable.
8. A guided first task demonstrates a preview and requires no workflow programming.

For the simplest first-use path, browser uploads create copies inside the workspace volume. Persistent “find files in this folder” access requires a previously configured scoped bind mount or the consumer setup helper obtaining the folder choice and updating only the validated project configuration. The web application must not gain Docker-daemon access just to add mounts. The UI can browse only already authorized roots.

Advanced users can invoke documented Compose commands. Ordinary users should not edit YAML, know container names, or select a GPU driver manually to perform a supported task.

The launcher must reject a remote Docker context for local-first mode. It may only operate a validated, application-owned Compose project. Do not mount `/var/run/docker.sock` or the Windows Docker pipe into the app or worker containers. If future dynamic worker provisioning needs a privileged component, give it a separate narrow protocol and security decision.

## 4. Simple interface

### Primary navigation

- **Tasks:** start a task, inspect progress, pause/cancel, and review results.
- **Workflows:** choose a recipe or connect a few named steps.
- **Files and results:** see authorized inputs, generated artifacts, and provenance.
- **Settings:** workspace access, email connection, local models, resource mode, and updates.

Agent configuration belongs inside a workflow's advanced settings initially. Each role defaults to “Auto (recommended)” and can have a separate qualified model profile. Per-agent overrides are available in advanced settings, with a preview of their effect on total downloads, peak memory, and expected switching time. Do not make a first-time user create agents, choose models, design a graph, and configure credentials before seeing a useful preview.

### Example first task

“Find this month's sales spreadsheets, calculate totals by region, and prepare an email summary.”

The interface shows:

1. **Find files** — choose an authorized folder and date rule; show matched files before computation when selection is ambiguous.
2. **Calculate** — show the interpreted columns, currency/units, date handling, and proposed operations.
3. **Review results** — show exact computed totals and source references, with exceptions separated from successful rows.
4. **Prepare email** — show the recipients, subject, body, and attachments.
5. **Send** — execute only the authorized action; distinguish confirmed submission from uncertain delivery.

A user can save this as a workflow. On later runs, unchanged low-risk steps can execute under the saved policy. Recipient changes, changed permissions, new attachments, or a broader operation require the appropriate renewed review.

### Connecting agents

Provide named roles such as “Find files,” “Analyze tables,” and “Write summary.” Display their typed inputs and outputs in everyday language. Connecting “Selected spreadsheets” to “Calculate totals” means passing artifact references through the workflow, not copying every cell into a chat transcript.

The initial graph editor uses static typed workflows and must prevent incompatible links, unbounded loops, missing inputs, and access outside a role's permissions. A guided ordered list supports common workflows; an optional canvas exposes branches and parallel steps. Multiple agents are logical roles and contexts, each with a qualified model profile. On constrained laptops a shared pool loads one model at a time; successive roles may use different models. Share one model across roles when that avoids needless cold loads or gives better qualified results. Larger resident sets require measured global admission.

### Progress and recovery

Use concrete statuses: downloading, reading files, calculating, preparing summary, waiting for review, sending, completed, paused, and needs attention. Show which files are involved and offer cancellation. Do not display invented percentages for model reasoning. Show elapsed time and measured estimates where available.

After restart or sleep, resume from durable state. If an email's submission outcome is unknown, say so and offer reconciliation instead of an automatic duplicate send. Long downloads must support pause/resume with integrity checks before activation.

## 5. Automatic model selection

Automatic selection is a deterministic application policy over a curated catalog, not a model's unrestricted choice of another model to download.

### Catalog record

Each entry should contain:

- Publisher, repository/artifact identity, immutable revision/digest, verified file hashes, total bytes, and license identifier/link.
- Supported inference-adapter versions, model format, tokenizer and chat-template identity, quantization, and architecture.
- Measured memory envelopes by context/concurrency and qualified hardware/backend classes.
- Task-family evaluation results: extraction, constrained planning, summarization, tool calling, and languages.
- Known unsupported tasks, failures, context limits, and maximum validated tool/schema sizes.
- Catalog version, evaluation date, benchmark environment, provenance, and revocation status.

“Publicly downloadable” alone does not establish open-source licensing, permission to redistribute weights, or quality for the task. The UI should disclose the actual license and follow any upstream gating requirements. Never enable remote-code execution from a model repository as an incidental download step.

### Selection algorithm

1. Read the complete workflow and each role's task requirements, the user's language, permissions, privacy mode, and chosen preference for speed, quality, or lower resource use.
2. Inspect locally available memory, CPU features, accelerator availability, Docker VM/cgroup limits, disk space, and power mode.
3. Filter the catalog by license policy, immutable artifact identity, compatible runtime, and known capability requirements.
4. Exclude candidates that fail the role's quality gate and evaluate approved model combinations across the complete workflow. Narrower tasks may help smaller models, but a smaller model must not be substituted solely because it fits in RAM.
5. Estimate total host and container memory for each proposed resident set and transition, download/storage bytes, cold-load costs, and role context requirements. Mark estimates explicitly.
6. Among combinations that pass quality and hard resource gates, rank by the user's declared mode: faster end-to-end completion, higher qualified quality, or lower resource use. Prefer suitable installed/warm models when this improves that objective. The selected plan may use one shared model or different models per role.
7. Explain the choice in plain language and show optional alternatives.
8. After user-authorized download, verify integrity, run bounded local probes for models and planned transitions, and record observed footprints and compatibility. Do not label an estimate “measured” before this step.
9. Persist every role's selection, versions, and residency policy for the run. A model/backend/context change creates an explicit version transition and invalidates affected cached/evaluated assumptions. A resource fallback may use only another qualified configuration; otherwise it requires new qualification. Never drop required evidence just to fit.

The initial probe should check loading, structured output/tool-call compatibility, cancellation, representative latency, and memory. It is a compatibility test, not proof of broad reasoning quality; quality evidence comes from the controlled evaluation suite.

### Memory-aware model pool

Use one global reservation mechanism across resident models, active KV caches, inference buffers, deterministic workers, and the UI/host budget. Per-agent settings express a logical model choice; they do not immediately start one process or allocate one complete model per agent. Requests lease a qualified model instance through the pool.

For constrained mode, serialize inference and use load/use/unload transitions with acknowledged memory release before the next model loads. For enhanced mode, retain a compatible set of warm models only when the complete resident set and anticipated work fit the measured budget. A resident model cannot be evicted while a request depends on it; cancellation and unload have bounded completion paths.

Compare a shared-model baseline against specialized models on end-to-end task success, latency, peak memory, and storage. A model cached on disk is not a warm model in RAM. Repeated cold swaps may make several small models slower than one shared model. Group compatible ready work where dependencies permit, while keeping fair scheduling and the original workflow semantics.

### Consumer choices

The default workflow card is **“Recommended for this computer.”** Explain why: available memory, total download size, tested task types, and whether acceleration is available. Show which roles share a model, which use a different model, and how many models may be resident together. Distinguish total disk footprint from peak RAM, and label switching-time and memory estimates until measured on this computer.

Offer **“Faster,” “Higher quality,”** and **“Lower memory”** modes over qualified combinations. Advanced per-agent settings can expose publisher/model name, quantization, context, backend, and thread count. Changing a setting triggers a new combined memory check and may require new task-quality qualification; an experimental configuration must not silently inherit the normal qualified status.

A blocked workflow should say what can still run: use a fixed recipe, close memory-heavy applications, select a qualified smaller task, or wait until more memory is available. It must not quietly route the request to a paid or cloud model.

## 6. Resource, storage, and privacy boundaries

Docker adds installation and runtime complexity even while simplifying dependency packaging. Budget the browser, Docker VM, app, workers, and any host-side inference process together. Containers cannot infer total host pressure reliably from a cgroup limit alone; a launcher/host probe may provide a narrow local capability report. A 16 GB system remains the principal design target; 8 GB is conditional constrained support.

Use native architecture images. Test both amd64 and arm64; emulation is a fallback requiring separate qualification. Bound worker count, spreadsheet memory, model concurrency, and CPU threads. Reserve responsiveness for the browser and other applications.

Keep model files and mutable state in separate volumes. Mount selected source folders read-only by default and use a distinct output directory. Do not mount the whole home directory. Database backups must use a supported consistent backup operation, not a blind copy of a live database file. Updates must preserve model caches and user files unless the user requests their removal.

A container does not automatically inherit the host OS keychain. The Docker-only profile needs an explicit supported credential-storage mechanism and, when required, user unlock. A future host credential broker is a separately permissioned optional helper; never pass email secrets in command arguments, compose files, or browser-local storage.

The published UI port must bind to loopback. Require an installation secret/session, reject unexpected origins, protect state-changing requests, and avoid placing credentials in URLs or browser storage. Access to localhost is not an authentication policy. Network-enabled email/download operations require explicit connector policy; calculation workers should not have general outbound access.

### Docker Model Runner qualification caveats

Docker documents its Model Runner API as unauthenticated. It also documents model-name telemetry requests in Docker Engine mode and Desktop behavior controlled by the usage-statistics setting. [D-S02](https://docs.docker.com/ai/model-runner/)

Therefore the optional adapter must restrict API reachability, expose only necessary inference operations, and separate model-management permissions. It must declare its external metadata behavior. A strict offline profile should use the standalone local inference path unless network testing proves the chosen DMR configuration satisfies that profile. Local inference and network silence are distinct properties.

Do not claim that Docker Desktop resource settings limit a DMR/native-host process that runs outside its VM. Apply and measure that process's own budget.

## 7. Acceptance tests for this design

| Area | Required acceptance evidence |
| --- | --- |
| Clean setup | On a supported clean machine, a user with Docker installed can start the app and complete a preview without installing source-language toolchains. |
| Missing prerequisite | Missing/incompatible Docker, unavailable virtualization, or a remote context produces an actionable explanation before work starts. |
| Locality | A downloaded-model offline workflow succeeds with egress blocked; any required email/download network access is separately visible and authorized. |
| Hardware | 8/16/32 GB classes run under measured host and VM limits; memory admission prevents unsafe loading rather than waiting for an OOM crash. |
| Model choice | Per-role recommendations and residency plans are deterministic from versioned inputs and the selected user mode; unsupported licenses, mismatched hashes, unavailable backends, and failed capability probes are rejected. |
| Advanced override | Changing a role's context/model/backend rechecks the combined plan, requalifies affected behavior, and preserves the new configuration; required evidence is never silently truncated. |
| Model pool | Two models that fit separately but not together are serialized; active models cannot be evicted; cold/warm transitions, failed unload, cancellation, and memory-pressure fallback preserve correctness. |
| Mac acceleration | CPU-container and optional host Metal/DMR paths are tested independently; no generic Metal-passthrough assumption. |
| User workflow | An ordinary user can choose files, connect supported roles, preview calculations, and review an email with keyboard or screen reader. |
| Permissions | Workflow edits cannot enlarge directory, network, or email access without the appropriate policy transition. |
| Recovery | Interrupted download, worker crash, browser refresh, sleep/wake, and uncertain email outcome each preserve correct state. |
| Upgrade/uninstall | A digest-pinned update has a rollback path; export and uninstall clearly distinguish app images, model cache, and user data. |

These checks supplement numerical coverage. A high line-coverage score does not replace hardware, browser, recovery, or security validation.

## 8. Source register

Retrieved 2026-12-03; links are mutable official documentation and should be rechecked before release.

- D-S01: [Docker Compose installation](https://docs.docker.com/compose/install/).
- D-S02: [Docker Model Runner overview, execution environment, API access, and privacy](https://docs.docker.com/ai/model-runner/).
- D-S03: [Docker Model Runner inference engines](https://docs.docker.com/ai/model-runner/inference-engines/).
- D-S04: [Docker Desktop resources and WSL2 distinction](https://docs.docker.com/desktop/settings-and-maintenance/settings/).
- D-S05: [Docker Desktop license agreement overview](https://docs.docker.com/subscription-billing/desktop-license/).
- D-S06: [Models in Compose](https://docs.docker.com/ai/compose/models-and-compose/).
- D-S07: [Docker Desktop GPU support](https://docs.docker.com/desktop/features/gpu/).
- D-S08: [Docker Desktop WSL2 backend](https://docs.docker.com/desktop/features/wsl/).
