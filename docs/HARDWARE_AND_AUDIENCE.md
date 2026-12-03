# Hardware and audience evidence

**Research date:** 2026-12-03\
**Status:** Proposed product targets; no framework performance measurements exist yet.\
**Audience:** Ordinary laptop owners performing document, spreadsheet, and communication tasks.

## 1. Decision

Design a useful **8 GB constrained mode**, make **16 GB the main performance target**, and offer **32 GB and larger machines an enhanced mode**. Require neither a discrete GPU nor an NPU. Support CPU inference and use a verified accelerator when available. Each agent role has a qualified model profile and may use a different small local model. A memory-aware pool controls total residency: constrained machines load one model at a time, while better-equipped machines may retain a measured compatible set. Share one model across roles when that is the better quality/resource tradeoff.

These tiers are engineering recommendations. They are **not** a finding that 16 GB is the statistical mode of all laptops worldwide. This research did not find a representative, public, global installed-laptop census covering RAM, CPU, GPU, free storage, and operating system together. We should not invent one by combining incompatible samples.

The product uses **Docker Compose plus a local browser interface**, with Windows, macOS, and Linux as intended v1 targets. Consumer betas may be staged; every release must name the platform/deployment modes actually qualified. Docker Desktop or Docker Engine is an explicit prerequisite. A supported thin launcher/setup helper is required for the normal consumer distribution to check prerequisites, establish a local session, manage approved folder access, and open the browser. A native UI shell such as Tauri remains optional. See [Deployment and UX](DEPLOYMENT_AND_UX.md). Linux can lead the engineering preview, but a Linux-only developer installation should not be described as a finished cross-platform consumer release.

## 2. What the evidence actually establishes

| Evidence | Observation on the research date | Valid use and limitation |
| --- | --- | --- |
| Valve Steam survey, Windows sample, November 2026 | 16 GB: 41.23%; 32 GB: 38.46%; 8 GB: 6.81%. Participation is optional and anonymous. | Confirms several important memory classes in an active gaming population. It mixes laptop and desktop machines and must not be used as a census of ordinary laptop users. [HW-S01](https://store.steampowered.com/hwsurvey/operatingsystem?platform=pc) |
| StatCounter desktop OS usage, November 2026 | Windows: 76%; OS X: 10.83%; macOS: 5.27%; Linux: 6.12%; Chrome OS: 1.78%. Keep the provider's labels rather than silently combining them. | Helps prioritize OS testing. These are observed web page views, not ownership, shipments, users, or a laptop-only sample. The provider explicitly combines desktops and laptops. Recent figures may be revised. [HW-S02](https://gs.statcounter.com/os-market-share/desktop), [HW-S03](https://gs.statcounter.com/faq) |
| Apple MacBook Neo specifications | 8 GB unified memory; 256 GB or 512 GB SSD; Arm-based Apple chip with integrated graphics. | Demonstrates that a current consumer notebook can still have 8 GB. Product specifications do not disclose its installed-base share or local-agent performance. [HW-S04](https://www.apple.com/macbook-neo/specs/) |
| Apple 13-inch M5 MacBook Air specifications | 16 GB unified memory, configurable to 24/32 GB; 512 GB base SSD. | Provides a contemporary 16 GB test configuration. It does not establish a market average. [HW-S05](https://support.apple.com/en-ie/126320) |
| Lenovo IdeaPad Slim 3 15AMN8 PSREF, revision dated 2026-11-25 | Configurations include 4/8/16 GB soldered memory, integrated shared-memory Radeon graphics, and 2-core or 4-core processors. | Demonstrates a lower-resource laptop family that a consumer product should account for. Available configurations are not sales-frequency data. [HW-S06](https://psref.lenovo.com/syspool/Sys/PDF/IdeaPad/IdeaPad_Slim_3_15AMN8/IdeaPad_Slim_3_15AMN8_Spec.pdf) |
| Microsoft live Surface Laptop comparison | Listed current models begin at 16 GB, with 256 GB or 512 GB entry storage depending on model. | Another contemporary configuration sample. A search-index result showed an older 8 GB variant; this document uses the opened live page instead and does not merge model generations. [HW-S07](https://www.microsoft.com/en-us/store/b/buy-surface-laptop) |
| Windows 11 minimum requirements | Microsoft lists 4 GB memory and 64 GB storage among the installation minimums. | An OS minimum is not a recommended local-LLM configuration and says nothing about the most common laptop. [HW-S08](https://learn.microsoft.com/en/windows/whats-new/windows-11-requirements) |

The defensible conclusion is that **8 GB and 16 GB consumer configurations deserve explicit support planning**, while a 32 GB-only design would exclude relevant current and older hardware. CPU model, cooling, memory bandwidth, available memory, and competing applications prevent a RAM-only compatibility decision.

The JSON companion preserves source URLs, evidence types, observations, and caveats. Refresh mutable surveys and product pages before publishing numerical market claims.

## 3. Proposed support tiers

The parameter ranges below are **candidate model classes for benchmarking**, not promises of model quality, speed, or universal fit. The catalog must publish measured compatibility for each exact model revision, quantization, context setting, backend, and workflow.

| Tier | Hardware target | Candidate starting configuration | Product behavior |
| --- | --- | --- | --- |
| T0: conditional deterministic use | Below 8 GB, or insufficient available memory, **only if deployment prerequisites and measured app budgets are met** | No generative model by default | Allow qualified saved deterministic workflows, calculations, result inspection, and reviewed drafts. If Docker or the app cannot run within budget, the device is unsupported. No silent cloud fallback. |
| T1: constrained | 8 GB RAM; 64-bit CPU; integrated graphics permitted | Qualified roughly 1–3B quantized candidates by role; short context; at most one resident model and active inference request | Prefer guided recipes, bounded planning, small previews, and serial load/use/unload. Models may differ by role. Release only after each profile and the complete workflow pass the quality/resource gates. |
| T2: mainstream target | 16 GB RAM; modern 64-bit laptop CPU; SSD | Qualified roughly 3–8B candidates or smaller role-specific models; resident set selected from available memory and measurements | Start with serial inference and one model resident. Retain compatible smaller models together only after measurement. Concurrent deterministic I/O remains within the global budget. |
| T3: enhanced | 32 GB or more, with optional supported GPU | A qualified roughly 7–14B option or a compatible set of smaller role-specific models | Retain several models or use larger contexts/parallel inference only after profiling combined peak usage. More memory does not authorize more powerful actions. |

Do not display these parameter counts as the main consumer choice. Present task-oriented options such as “Small download,” “Recommended for this computer,” and “Higher quality, slower,” with actual bytes, measured expectations, and limitations. A small model that fails a workflow's quality gate must not be offered as an equivalent substitute.

### Per-agent models and pool scheduling

Splitting work into narrower tasks can make smaller specialized models useful, but this is a hypothesis to evaluate per role and across the complete workflow. It does not guarantee that a small model will follow tools correctly or that several small models will outperform a stronger shared model. Measure extraction, planning, handoffs, and final report fidelity together.

The scheduler first enforces task-quality gates, then optimizes the user's selected mode: faster completion, higher quality, or lower resource use. It considers installed models, the current resident set, expected loading costs, context needs, and deterministic workers. Two individually fitting models may not fit together. A model retained in RAM is a warm resident model; a model cached only on disk still incurs loading and possibly page-fault costs. Frequent cold switching can erase any gain from a smaller model. Schedule compatible ready steps together where dependencies allow, without starving other runs or changing workflow meaning.

Show both total model download/storage and estimated or measured **peak resident memory** for the proposed workflow. Model count alone is not a memory estimate. The constrained default is one model resident at a time, which permits different models across successive agent roles rather than permanently restricting all roles to one model.

An SSD is the recommended model-storage medium. Test externally stored models because the user may choose a removable drive, but benchmark cold starts separately and handle disconnects as recoverable failures. The amount of **free** disk space matters more than total nominal drive capacity.

## 4. Memory admission, not model-name guesswork

Before starting a run, estimate and then observe the complete peak footprint:

`sum(resident-model weights, buffers, and KV caches) + runtime/UI + tool workers + data working set + Docker/VM overhead + safety reserve`

A 4-bit raw weight estimate is `parameter_count × 4 / 8` bytes. For example, 3 billion parameters imply approximately 1.5 GB of raw weight bits. That is a lower-bound illustration: scales, mixed-precision tensors, metadata, buffers, and the context cache increase actual requirements. Model file size is not the complete process memory requirement.

Integrated or unified graphics share memory with the OS and applications. Do not count shared GPU memory as an additional independent pool. Avoid double-counting mapped pages while still monitoring real memory pressure and swap behavior.

Admission control should:

1. Inspect physical memory, currently available memory, architecture, CPU capabilities, usable accelerator memory, disk space, and power state locally.
2. Select only a previously qualified backend/model combination or clearly label an unqualified user import.
3. Reserve room for the OS, the interface, and anticipated tool working sets before loading a model.
4. Probe loading and representative requests, observe the actual footprint, and select only context/concurrency combinations already qualified for that task; otherwise perform new qualification. Do not truncate required evidence merely to fit.
5. Reassess pressure before opening a large workbook or loading another model. Reserve the peak of any proposed transition, including overlap; on constrained machines wait for unload completion before the next load.
6. Stop admission and pause safely rather than intentionally relying on heavy swapping.

Initial development candidates can use short contexts such as 2K–4K tokens on T1 and 4K–8K on T2. These are tunable experiment settings, not performance claims. Reserve output tokens within the model's effective context, include tool schemas in the budget, and validate long-context behavior separately.

Docker changes the admission budget. Containers may see a VM limit below physical host RAM; an optional host inference service consumes host RAM outside the container limit. Check both budgets. Docker documents a 50% host-memory default for its VM on Mac, Linux Desktop, and Windows Hyper-V, while WSL2 resources are configured separately. Do not assume every Docker installation has that exact limit or silently increase it. An 8 GB machine therefore receives conditional constrained support only after the complete stack passes its probe. [Docker resource settings](https://docs.docker.com/desktop/settings-and-maintenance/settings/)

For a download, compute required space from the manifest's actual artifact sizes, staging requirements, update rollback policy, and expected temporary files. Show the estimate before downloading. An opaque “20 GB recommended” rule cannot account for a user-selected catalog of several models.

## 5. Platform and accelerator policy

The upstream llama.cpp build documentation covers CPU builds, Metal, CUDA, Vulkan, and additional backends, as well as Windows Arm64. That establishes possible backend routes; it does **not** certify every device or driver for this framework. Pin and test the exact upstream revision that ships. [HW-S09](https://github.com/ggml-org/llama.cpp/blob/master/docs/build.md)

Intended v1 matrix; staged consumer betas publish a smaller qualified subset where necessary:

| Platform | Proposed status | Required proof before advertising support |
| --- | --- | --- |
| Windows 11 x86-64 | Intended consumer v1 target; support requires evidence | Tested Docker Desktop setup, verified amd64 images, CPU fallback, isolation, credentials, resume, data export/uninstall, representative Intel/AMD testing, and a signed consumer launcher. |
| macOS Arm64 | Intended consumer v1 target; support requires evidence | Tested Docker Desktop setup, verified arm64 images, CPU path, optional Docker Model Runner or native-host Metal path, permissions, resume, 8/16 GB tests, and a notarized launcher/helper. |
| Linux x86-64 | Engineering preview and intended v1 target | Explicit Docker Engine/Compose or Docker Desktop matrix, verified images, sandbox capability detection, credential handling, and supported consumer launch integration. |
| Windows 11 Arm64 | Required validation track; support status decided by release evidence | Native arm64 Linux images and compatible worker wheels, inference backend tests, Docker setup/update tests, and security parity. Do not silently treat x86 emulation as qualified native support. |
| Linux Arm64 / Intel macOS | Later or explicitly experimental until qualified | Native dependencies, maintained OS support, real hardware tests, and all required isolation controls. |
| ChromeOS, mobile, browser-only without the local Docker runtime | Outside initial supported deployment | Separate feasibility and packaging decision; no support inferred from a browser being available. |

An ordinary Linux container on macOS must not be assumed to expose Apple Metal. Docker Model Runner explicitly runs its inference engines outside containers on Mac/Windows and documents Apple Silicon Metal support. Its versioned adapter is optional; the portable CPU container remains the baseline. [Docker Model Runner](https://docs.docker.com/ai/model-runner/), [DMR inference engines](https://docs.docker.com/ai/model-runner/inference-engines/)

Use runtime CPU-feature dispatch or distinct verified binaries. A build optimized for the developer's processor must not crash on another user's laptop. Accelerators are optional optimizations; failed initialization must produce a safe CPU fallback or an honest compatibility explanation, never an unannounced remote request.

Treat NPU acceleration as a separate qualified backend, not an inference-speed assumption based on advertised TOPS. A workflow's latency and quality are measured end to end.

## 6. Consumer experience requirements created by this audience

- After the documented Docker prerequisite, install and launch without requiring Python, Rust, Git, source compilation, or routine terminal use. The supported thin launcher checks Docker and opens the local browser UI; it explains missing Docker/virtualization requirements. Manual Compose remains an advanced route.
- Show download size, disk location, model license information, and whether internet access is required for each action.
- Give an ordinary user a recommended compatible model rather than a list of unexplained quantization acronyms.
- Explain local processing and outbound email separately: an email intentionally leaves the device, while local inference remains local.
- Provide file/folder pickers, visible permissions, previews of spreadsheet changes, an email preview, clear progress, and cancellation.
- Preserve work across sleep, wake, app restart, battery-saving transitions, and intermittent connectivity.
- Offer a low-power mode and an “only while plugged in” option for longer runs. Keep pause/resume behavior explicit.
- Make failures actionable: insufficient memory, missing removable drive, unsupported formulas, unavailable credentials, and uncertain email delivery require different messages.
- Support keyboard navigation, screen readers, scaling, and non-English filenames from the first consumer beta.
- Keep diagnostics local by default. Any optional research export must be user-initiated or separately opted in and exclude document content, file paths, email addresses, and credentials.

These are proposed product requirements, not claims about the present scaffold.

## 7. Benchmark and validation plan

Acquire or borrow real machines before choosing a minimum supported model. RAM-limited containers are useful for automated resource tests but do not reproduce laptop bandwidth, cooling, drivers, or battery behavior.

Use at least these validation classes: an 8 GB Intel/AMD integrated-graphics laptop; an 8 GB Apple laptop; a 16 GB Intel/AMD laptop; a 16 GB Apple laptop; a Windows Arm64 laptop; and a 32 GB machine with optional acceleration. Include an older low-power CPU. These are test classes, not a purchasing recommendation or market-share weighting.

For each qualified combination, record:

- Exact OS/build, CPU, physical memory, accelerator/driver, power mode, and thermal conditions.
- Exact per-role models and tokenizer/template revisions, quantization, backend revisions, context, concurrency settings, and resident-set policy.
- Cold start and warm start; model load/unload transitions; first-token latency; prompt processing and generation rates; combined peak memory; swap/page-fault behavior; and complete workflow latency.
- Task success, unsupported tool-call rate, spreadsheet correctness, recovery success, and approval/permission enforcement.
- GUI responsiveness while inference and spreadsheet workers run together.
- A sustained-run result after warm-up and a battery-mode result, not only a brief plugged-in benchmark.

Never compare raw tokens/second across different tokenizers as if it were a complete user-experience measure. Report successful workflow completion and the amount of human correction alongside inference throughput.

Release gates are per tier and workflow. A model can qualify for simple extraction while failing open-ended planning. A platform can qualify for read-only workflows before a connector's credential or isolation implementation qualifies for writes; the interface must make the distinction visible.

## 8. Close the evidence gap with an opt-in pilot

Public data should inform the initial matrix, then actual intended users should refine it. Recruit a varied pilot across the planned OS and memory classes. Offer a local compatibility report that the user can inspect and choose to share. Collect only broad hardware class, runtime version, task family, timing, peak memory, and coarse success/failure labels.

Record how participants were recruited. A convenience sample of enthusiastic developers is not representative of ordinary laptop users. Publish counts and selection limitations rather than a fictional population coverage percentage. Update the support matrix when measured quality and resource use justify a change.

The decision to support 8 GB is therefore a deliberate accessibility goal. Whether a particular local model can deliver a given workflow on that tier remains an engineering question to answer with measurements.
