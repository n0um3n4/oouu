# Performance and resource engineering

Status: proposed budgets and benchmark plan. The pinned Linux CPU candidate has a reproducible synthetic measurement path. Complete workflow, battery and hardware-tier benchmarks remain pending.

## 1. Product objective

Keep an ordinary laptop usable while a local workflow runs. Optimize verified useful work per unit of time and memory, not tokens per second in isolation. The hardware evidence and support policy are in [Hardware and audience](../HARDWARE_AND_AUDIENCE.md). The profiles below are initial engineering hypotheses and must be reconciled with the capability spike before becoming release promises.

Docker Compose services and a localhost browser UI are the primary deployment. No discrete GPU is assumed. CPU fallback must be a tested deployment, not merely a compilation option. A GPU-qualified model must be evaluated independently on the CPU-only path. Available memory, instruction set, thermal behavior and storage speed matter more than a marketing CPU label.

## 2. Initial resource profiles

| Physical RAM class | Product mode | Initial inference/residency policy | Initial context ceiling to test | Worker policy |
| --- | --- | --- | --- | --- |
| 8 GB | Constrained; only models/workflows that pass the device probe | One sequence; one resident model, serial profile swaps | 2,048 tokens | One bounded data worker; pause overlap during memory pressure |
| 16 GB | Main qualification target | One sequence/resident model by default; measured exceptions only | 4,096 tokens | One data worker; allow measured low-memory I/O overlap |
| 32 GB+ | Enhanced | Multiple resident profiles or sequences only after peak-budget qualification | 8,192 tokens | Additional workers only after resource reservation |

These are proposed starting settings, not statements that a particular parameter-count model will fit or complete the task. A workflow requiring more context must reduce retrieved material, split deterministic work, select a compatible qualified model or explain why it cannot run. Silently truncating safety instructions or spreadsheet evidence is not acceptable. A smaller context, different quantization or smaller model constitutes a different qualified profile; do not automatically shrink it to fit and assume the earlier quality evidence still applies.

Start the admission-policy experiment with an application process-group budget around 40% of physical RAM, further limited by observed host available memory, Docker VM available memory, container/cgroup limits, and an OS/browser/VM reserve. Effective capacity is the minimum applicable limit; container-visible memory must never be interpreted as the whole host capacity. Test alternative policies rather than hardcoding that percentage as a universal optimum. The budget includes inference, KV cache, workers, UI, core and temporary buffers. User-approved overrides still require an out-of-memory recovery path and a warning about responsiveness.

An 8 GB host with a 4 GB VM allocation does not offer 8 GB to inference. Docker Desktop exposes VM resource limits, while WSL 2 uses its utility-VM limits; the installer/probe must inspect and explain the actual mode. [P5] An 8 GB profile can be refused for particular workflows or models when Docker overhead leaves insufficient headroom. Never make 8 GB support a blanket promise.

Record the final memory cap as bytes in the selected hardware profile. A model is admitted only when the conservative estimate plus a safety margin fits the reservation. Probe on first launch and after model/backend changes. Re-probe at admission because other applications may now occupy memory. Stop accepting new runs on pressure; cancel or pause only at safe boundaries, with visible status.

## 3. Memory is more than the downloaded model

Use this accounting model:

Total reserved peak working set = all resident model weights + per-instance inference work buffers + active and retained context/KV state + bounded generated-output buffers + active and admitted/pending data-worker reservations + artifact buffers + core/UI + safety headroom.

Queued work that is not admitted consumes only its bounded queue metadata; once admitted, its prospective peak allocations count before the process starts. Avoid double-counting truly shared pages but never treat model-file size as process working set.

A four-bit weight estimate is only a lower-level storage approximation; quantization metadata, architecture, context, backend and parallel sequences add memory. llama.cpp exposes independent context, sequence and KV settings; its documentation notes the relationship between context/concurrent sequences and cache use. [P1] Qualification must record those settings with the model artifact hash.

Agents may use different specialized qualified model profiles. A central pool owns loading, ready leases, idle residency and eviction; agents never independently create model processes. It controls a pre-provisioned Rust inference supervisor through authenticated catalog-profile operations, not Docker-engine calls or arbitrary process arguments. On constrained devices, one resident model is the default and different roles run through serial model swaps. Larger machines may keep several models resident when their combined measured peak, active contexts and pending-worker reservations fit. This is a resource decision, not a requirement that every agent own a permanent model.

Share weights/server instances when agents request the same qualified model/backend/template configuration and isolation permits it. Keep contexts, budgets and permissions independent. Evict only unleased instances; release memory reservations only when unload/termination is confirmed. Do not retain unlimited inactive KV caches. A smaller task-specific model is preferred only when its task and composed-workflow evaluations pass.

Use content-addressed artifacts to pass large tables between steps. The broker materializes only the current job's inbox/output slot for a worker; no worker mounts the entire store. Reuse a slot only after its prior process tree is reaped and access/data are cleared. Messages should carry references, selected schemas, bounded samples and aggregate results. Do not serialize the entire workbook for every agent turn. Hash and inspect once, then reuse verified immutable artifacts where the authorization scope permits it.

Measure process-group working set carefully. Summing RSS can double-count shared pages. Record RSS/working set, proportional or private memory where the OS exposes it, GPU allocation and swap/compression pressure separately. Define which metric enforces each platform's limit.

## 4. Automatic and guided model choice

All model profiles execute locally; cloud fallback is outside this product scope. Model eligibility is computed from hardware and task requirements before ranking candidates. Filter by license/redistribution policy, artifact verification, native architecture, backend compatibility, context requirement, tool/structured-output qualification, effective host/VM/container memory and task evaluation results. Rank eligible candidates per agent/task by measured task quality, composed-workflow quality, responsiveness, memory and download size. Include a small-step decomposition profile and deterministic-only steps where they suffice. Provide an explanation and a manual choice among qualified alternatives.

A short local probe can refine estimates after download; it is not permission to fetch another model silently. Offer a smaller qualified model or deterministic-only operation when the probe fails. Cache results by role/task/model/template/backend/hardware/settings tuple and invalidate when any material component changes. A workflow mixing several small models needs an end-to-end evaluation in addition to individual role scores: mistakes can propagate across handoffs, and high per-step accuracy does not establish acceptable complete-task reliability. Model parameter count alone is not an eligibility test. Compile each agent's ordered allowed fallback profiles into the run identity. Escalation records the attempt profile and repeats admission with its actual peak requirement; a profile outside that chain needs a revised plan.

## 5. One global resource scheduler

Track at least these resources: model sequences, estimated memory bytes, CPU slots, data-worker slots, decompression quota, artifact bytes, connector concurrency and per-workflow token/time budgets. Reserve resources before dispatch; release with structured cleanup. Allow cancellation and UI control messages even when work queues are saturated.

Avoid nested oversubscription. Eight inference threads plus eight Polars threads plus four Python workers can overwhelm an ordinary laptop even if each component believes it is using the machine efficiently. Set library limits before process initialization, then tune with full-workflow benchmarks. Polars explicitly documents startup-time configuration of its thread pool. [P2]

Priority policy: interactive review/cancellation first; foreground user tasks next; explicitly enabled background tasks last. Use fair scheduling across independent runs and a maximum uninterrupted quantum at supported boundaries. Within the currently dependency-ready set of the static MVP DAG, use model affinity to reduce avoidable reloads. Aging or a bounded wait prevents a rarely used profile from starving. Affinity never makes a task ready before its dependencies, changes an approved operation, or bypasses a resource/quality gate. Dynamic subgraphs are deferred. A user should be able to pause background work without losing durable progress.

Keep inference admission separate from external I/O retries. Backoff occupies scheduling state, not an executor thread. Retry budgets count attempts, elapsed time and tokens; retries cannot bypass global limits. Failed generations consume resources and must be included in reported cost/energy and latency.

## 6. Data processing strategy

For CSV and columnar files, use projection, predicate pushdown, typed parsing and lazy query execution. For Excel files, inspect metadata and selected sheets/ranges before materializing a table. Prevent accidental loading of every sheet, embedded object or style into memory.

Use streaming only where the selected query plan supports it. Polars notes that lazy queries may execute again when reused and that some operations require in-memory processing; streaming support must be checked for the actual plan. [P3] Cache explicitly at useful materialization points under the artifact quota.

Bounds belong to the parser and operation contracts: compressed size, decompressed size, ZIP member count, XML depth, sheet count, cell count, string length, total output rows, join cardinality and execution deadline. A small input file can cause a large expansion or Cartesian join. Estimate join/group cardinality and reject or spill to bounded storage before exhausting RAM.

Use exact approved numeric operations for critical totals. Higher throughput does not justify approximate financial results. Store intermediate numeric representation and rounding policy in provenance. Verification time is part of task latency, not excluded from the benchmark.

## 7. Disk, models and removable storage

Keep the live control database on supported local storage and expose a clear backup/export mechanism. SQLite WAL does not work over network filesystems and allows a single writer at a time; long readers can delay checkpoint progress. [P4] Keep transactions short, monitor WAL size and test crash-safe backups with the database API rather than copying only the main file during activity.

Let users choose a model directory, including an external drive. Resolve drive identity, free space and write permissions before downloads. Use temporary partial files, resumable transfer verification and atomic publication. Revalidate after a drive disappears or is replaced. Do not mistake a partial file for an installed model.

External HDDs may make cold loading much slower than SSDs. Present measured cold-start results and offer an optional local cache with clear space usage. Do not copy many-gigabyte models without user authorization. Keep executable binaries and mutable runtime state distinct from model storage.

Account for downloaded model, temporary download, verification and rollback needs before admitting an update. Garbage collection must preserve artifacts referenced by active runs, approvals and rollback snapshots. Run deletion in bounded batches and test concurrent acquisition/deletion races.

## 8. Benchmark matrix

Run `make model-candidate-benchmark` on Linux x86-64 with `OOUU_BACKEND_ARCHIVE` and `OOUU_MODEL_GGUF` set to the previously downloaded pinned files. The command starts a fresh evaluator with only a loopback network interface. It records elapsed time for the entire synthetic column-mapping evaluation, the largest peak RSS of any waited-for llama.cpp child in KiB, and quality outcomes for both corpus splits. Each case starts a new backend process. The elapsed time includes asset verification, extraction, model loads, grading, and any extra held-out passes. Compare elapsed times for matching pass counts. Whole-machine and concurrent workflow memory still need separate measurements. [Linux resource accounting](https://man7.org/linux/man-pages/man2/getrusage.2.html)

The 0.5B and 1.5B candidates ran the same frozen 20-case corpus on Linux x86-64 with the same pinned backend and inference settings. The larger candidate reproduced 17 correct outcomes, including 7 of 8 held-out cases, in two offline runs. The table reports one observation for each candidate. The held-out scores describe this corpus and both profiles remain candidates.

| Candidate | All cases | Held-out cases | Elapsed seconds | Largest child RSS (KiB) |
| --- | ---: | ---: | ---: | ---: |
| [Qwen 0.5B](../../quality/linux-model-candidate-benchmark.json) | 13/20 | 5/8 | 34.9 | 614,348 |
| [Qwen 1.5B](../../quality/linux-model-reference-benchmark.json) | 17/20 | 7/8 | 57.2 | 1,813,712 |

Full workflow and hardware-tier benchmarks record these conditions.

- OS version, architecture, CPU model/instruction set, physical RAM and available RAM at start.
- Docker Engine/Desktop version, selected Linux VM/WSL backend, VM limits, container limits, image digest, native/emulated architecture and host filesystem sharing mode.
- GPU model/driver/backend when applicable; integrated/shared-memory GPU accounting. Ordinary Linux containers on macOS must not be assumed to provide native Metal. Qualify a native host llama.cpp or Docker Model Runner integration separately. Docker documents that Windows container GPU passthrough depends on the WSL 2/NVIDIA path; other acceleration mechanisms have their own support matrix. [P6]
- Storage type and whether the model is on an internal SSD, external SSD or HDD.
- Power mode, AC versus battery, thermal conditions and competing workload.
- Model repository/revision, exact file hash, quantization, tokenizer/template hash and backend commit/build flags.
- Context limit, prompt tokens, generated tokens, concurrency, thread caps and cache settings.
- Dataset/workflow hash, tool versions, seed/sampling settings and failure counts.

| Benchmark | Measure | Important variants |
| --- | --- | --- |
| Empty application launch | First useful UI, idle memory, idle CPU | Engine/VM already running versus cold; filesystem cache; background services stopped |
| Model qualification | Load time, first-token latency, prompt processing, decode throughput, peak memory | CPU, each approved accelerator, cold/warm, per-agent profiles, single/multiple residency |
| Model pool and switching | Eviction/load/switch latency, cache hit rate, queue fairness, transient peak, cancelled load cleanup | Serial swaps on small RAM; mixed-model residency; drive slowdown; repeated switching |
| Deterministic calculation | Rows/s, exactness, peak memory, bytes read/written | CSV/XLSX, nulls, locale, skewed groups, large strings |
| Complete spreadsheet report | Wall time, verified completion rate, total tokens, peak group memory | Fixed workflow versus shared-model agent workflow versus specialized small-model composition |
| Email review/send | Draft latency, review response, connector timeout behavior | Fake SMTP, accepted, refused, ambiguous acknowledgement |
| Cancellation | Acknowledgement time and actual worker termination | During decode, parse, export, queue wait and connector send |
| Sustained work | Throughput drift, temperature, memory growth, battery impact | At least a 30-minute soak plus a longer release soak; include VM memory and idle battery drain |
| Interference | UI responsiveness and unrelated foreground task latency | Browser/video call/light editing alongside the workflow |

Measure p50 and p95 only when the sample size supports the reported statistic; disclose count and method. Report cold and warm distributions separately. Include timed-out and failed runs in the outcome summary, not only successful fast runs. Never compare model rates at different context sizes or output lengths without making those differences explicit.

## 9. Proposed responsiveness gates

Freeze the reference machines and datasets before using these as release blockers. Initial experiments should test:

| Interaction | Proposed starting target | Qualification |
| --- | --- | --- |
| Local status/cancel acknowledgement | p95 at or below 250 ms | Core responsive even while model/data worker saturated |
| Hard stop of isolated non-connector work | Within 5 s after grace period expires | Process-tree termination and artifact reconciliation verified |
| Small table preview | p95 at or below 1 s after metadata is available | Bounded preview; excludes cold model load |
| UI first useful state | At or below 2 s on reference SSD machine | Must not wait for model initialization |
| Ordinary model-assisted step | Device-specific qualified budget | No universal tokens/s or completion-time guarantee |
| Memory stability | No unbounded growth during repeated runs | Compare quiescent memory after cache policy settles |

These are product targets, not achieved measurements. Cancellation cannot retract mail already accepted by a provider. UI acknowledgement, local cancellation and external effect status are three different observations.

## 10. Optimization order and release regression policy

1. Establish the fixed-workflow baseline and task correctness.
2. Profile full workloads to identify the actual bottleneck.
3. Reduce unnecessary model calls, context and table serialization.
4. Bound concurrency, reuse identical qualified model instances, and measure profile-switch overhead.
5. Optimize data operations and artifact reuse.
6. Evaluate quantization/backend/thread changes using both quality and performance suites.
7. Admit multiple resident models or concurrent sequences only when measured memory and quality permit them; consider specialized native code only when profiling warrants it.

Compare candidate releases against an immutable benchmark baseline on the same machine and settings. Investigate a sustained greater-than-10% regression in end-to-end latency or peak memory as an initial review trigger; variability and sample size determine whether it is a real regression. A necessary security or correctness change may justify a documented exception with user-facing impact and a follow-up plan.

## Sources

Accessed 2026-12-03. Framework budgets are proposals; cited sources establish upstream behavior.

- P1: llama.cpp server and memory settings: https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md and https://github.com/ggml-org/llama.cpp/blob/master/docs/multi-gpu.md
- P2: Polars thread pool: https://docs.pola.rs/py-polars/html/reference/api/polars.thread_pool_size.html
- P3: Polars lazy execution: https://docs.pola.rs/user-guide/lazy/execution/
- P4: SQLite WAL: https://www.sqlite.org/wal.html

- P5: Docker Desktop resource settings: https://docs.docker.com/desktop/settings-and-maintenance/settings/
- P6: Docker Desktop GPU support: https://docs.docker.com/desktop/features/gpu
