# Sources and evidence limits

**Research access date: 2026-12-03.** This date applies to every entry below. The index consolidates primary documentation and publisher data consulted during this blueprint's research; it is not a claim that every linked document was audited in full. IDs S01–S11 are stable references used by the architecture and model strategy. Closely related documentation is grouped under one ID.

## How to interpret the evidence

No representative public global census of installed laptops jointly covering RAM, CPU, graphics, storage, and operating system was found in this research. Steam describes an optional gaming sample; StatCounter measures web usage; manufacturers describe available products; operating-system requirements describe installation minimums. None establishes the world's most common consumer laptop. Proposed 8/16/32 GB support tiers are product decisions to validate on real devices.

Vendor pages, `stable` documentation, and repository default branches can change. Implementation must pin dependency versions, model revisions, quantizations, image digests, and supported configurations, then recheck the relevant behavior. A documented inference backend does not certify the complete application on that platform. Licensing summaries do not replace reviewing the selected artifact's and distribution's current terms.

Model sizes, memory budgets, concurrency policies, coverage thresholds, delivery estimates, and release gates in this blueprint are **design proposals unless the validation report explicitly identifies a measurement**. These sources provide no end-to-end performance benchmark for the proposed framework. Quality, latency, peak memory, cold model switching, warm residency, and external side effects require their own qualification.

Machine-readable research records: [hardware and Docker sources](research_hardware_sources.json) and [engineering sources](research_engineering_sources.json). Those records retain their original `HW-S`, `D-S`, and descriptive IDs; this index does not rename them.

## Core references

### S01 — llama.cpp project

[Upstream repository](https://github.com/ggml-org/llama.cpp).

**Evidence:** Upstream project identity, local C/C++ inference, installation routes, and server/documentation entry points. **Limit:** Project capabilities do not establish this framework's throughput, memory footprint, task quality, or supported-device matrix. Use a tested, pinned release rather than treating the mutable default branch as a release specification.

### S02 — llama.cpp function calling

[Function-calling documentation](https://github.com/ggml-org/llama.cpp/blob/master/docs/function-calling.md).

**Evidence:** Model- and template-dependent tool-call behavior, including native and generic handling. **Limit:** Supported syntax is not evidence of reliable tool choice or task completion. Qualify the exact model, chat template, engine revision, and generation settings together. Research alias: `llamacpp-tools`.

### S03 — Hugging Face model downloads

[Download guide](https://huggingface.co/docs/huggingface_hub/guides/download).

**Evidence:** Revision selection, file selection, and local caching in the official download client. **Limit:** Download functionality is not an endorsement of a repository or its license, provenance, or safety. The framework's origin allowlist, digest checks, staged publication, and refusal to execute downloaded repository code are additional design requirements.

### S04 — SQLite WAL and durability settings

[Write-ahead logging](https://www.sqlite.org/wal.html); [synchronous PRAGMA](https://www.sqlite.org/pragma.html#pragma_synchronous).

**Evidence:** WAL concurrency and filesystem constraints, checkpointing, and durability/performance differences between synchronization settings. **Limit:** A single-writer design and `synchronous=FULL` are proposed application choices; storage, filesystem, and crash behavior still require verification. A database transaction cannot itself make an external email send atomic. Research alias: `sqlite-wal`.

### S05 — openpyxl formulas, cached values, and input protection

[Formula usage](https://openpyxl.readthedocs.io/en/3.0/usage.html); [loading tutorial](https://openpyxl.readthedocs.io/en/stable/tutorial.html); [security guidance](https://openpyxl.readthedocs.io/en/stable/).

**Evidence:** openpyxl does not calculate formulas; `data_only` exposes stored values rather than a recalculation guarantee. Upstream also describes XML-related input risks. **Limit:** The formula reference is historical versioned documentation, not a dependency-version recommendation. Cached results may be absent or stale; current dependency versions and untrusted-file defenses must be qualified. Aliases: `openpyxl-formulas`, `openpyxl-loading`, `openpyxl-security`.

### S06 — Polars lazy execution

[Lazy execution guide](https://docs.pola.rs/user-guide/lazy/execution/).

**Evidence:** Deferred execution, materialization, repeated evaluation, and streaming execution concepts. **Limit:** Lazy or streaming APIs do not guarantee a bounded peak footprint for every query or input. Profile the actual plan, data shape, and selected version. Research alias: `polars-execution`.

### S07 — SMTP acceptance and uncertain outcomes

[RFC 5321](https://datatracker.ietf.org/doc/html/rfc5321).

**Evidence:** SMTP responsibility transfer, reply semantics, timeouts, and duplicate-transmission concerns. **Limit:** SMTP acceptance is not proof of delivery to a recipient's inbox. The framework's approval binding, outbox, and uncertain-outcome recovery are application protocols; a stable Message-ID is not a universal deduplication guarantee. Research alias: `smtp`.

### S08 — Docker Compose

[Compose overview](https://docs.docker.com/compose/); [installation routes](https://docs.docker.com/compose/install/).

**Evidence:** Compose application management, Docker Desktop installation routes, and the Linux Engine/plugin option. **Limit:** Cross-platform packaging does not guarantee equal host setup, resources, filesystem behavior, or acceleration. The consumer launcher and platform qualification matrix remain framework work. Research alias: `D-S01`.

### S09 — Docker Model Runner

[Model Runner overview](https://docs.docker.com/ai/model-runner/).

**Evidence:** Host inference engines on macOS/Windows, API access characteristics, and documented networking/privacy behavior. **Limit:** The documented unauthenticated API and model-name telemetry behavior require explicit adapter controls and validation. Do not advertise a selected configuration as network-silent without testing the relevant boundary. Research alias: `D-S02`.

### S10 — Docker Desktop resource controls

[Desktop settings](https://docs.docker.com/desktop/settings-and-maintenance/settings/).

**Evidence:** Configurable VM CPU/memory limits and backend-specific resource controls; the documented 50% memory default applies to specified Desktop backends. **Limit:** A configured limit is not fixed runtime overhead. WSL2 and host inference processes require separate accounting. Measure the complete application alongside the user's other applications. Aliases: `D-S04`, `docker-resources`.

### S11 — Qwen3 candidate model family

[Official project](https://github.com/QwenLM/Qwen3); [official Qwen3 announcement](https://qwenlm.github.io/blog/qwen3/).

**Evidence:** Upstream model-family information, released sizes, local inference routes, and the cited releases' licensing. **Limit:** Official model descriptions and reported evaluations do not prove performance on this workflow. Qwen3 is an initial candidate family, not a claim of being the newest or best option. Verify each selected artifact's revision, license, quantization, template, and task results before catalog admission.

## Hardware and inference evidence

### S12 — llama.cpp builds, server configuration, and memory considerations

[Build documentation](https://github.com/ggml-org/llama.cpp/blob/master/docs/build.md); [server documentation](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md); [multi-GPU documentation](https://github.com/ggml-org/llama.cpp/blob/master/docs/multi-gpu.md).

**Evidence:** Potential CPU and accelerator build routes, server context/concurrency settings, and memory considerations. **Limit:** Backend documentation and multi-GPU guidance do not provide consumer CPU-only benchmarks. Test the actual revision, device, driver, context, resident-model combination, and workload. Aliases: `HW-S09`, `llamacpp-server`, `llamacpp-memory`.

### S13 — Steam hardware survey

[Windows hardware and software survey](https://store.steampowered.com/hwsurvey/operatingsystem?platform=pc).

**Evidence:** Optional anonymous Steam-user hardware survey; the research record preserves November 2026 RAM percentages. **Limit:** Gaming participation, mixed laptops/desktops, and selection effects prevent inference to all consumer laptops. The page updates monthly. Its RAM categories are useful test configurations, not a population census. Research alias: `HW-S01`.

### S14 — StatCounter desktop operating-system usage

[Worldwide desktop OS share](https://gs.statcounter.com/os-market-share/desktop); [publisher methodology](https://gs.statcounter.com/faq).

**Evidence:** Observed web page-view shares and the publisher's method; November 2026 observations are recorded separately. **Limit:** This is usage on participating websites, not counts of owners, installed devices, or shipments. Desktop and laptop traffic are combined. Preserve the publisher's OS labels and allow for later revisions. Aliases: `HW-S02`, `HW-S03`.

### S15 — Apple consumer laptop configurations

[MacBook Neo specifications](https://www.apple.com/macbook-neo/specs/); [13-inch M5 MacBook Air specifications](https://support.apple.com/en-ie/126320).

**Evidence:** Manufacturer examples of 8 GB and 16 GB entry memory, storage choices, and integrated/unified-memory configurations. **Limit:** Listed options do not reveal sales or installed-base proportions. Unified memory is shared by the system and applications; these pages do not establish usable model capacity or workflow performance. Aliases: `HW-S04`, `HW-S05`.

### S16 — Lenovo lower-resource laptop configurations

[IdeaPad Slim 3 15AMN8 PSREF](https://psref.lenovo.com/syspool/Sys/PDF/IdeaPad/IdeaPad_Slim_3_15AMN8/IdeaPad_Slim_3_15AMN8_Spec.pdf).

**Evidence:** Manufacturer product-family configurations including 4/8/16 GB soldered RAM, integrated shared-memory graphics, and lower-core-count CPUs; recorded document date is 2026-11-25. **Limit:** Available variants do not reveal their frequency, and one product family is not representative of all Lenovo or Windows laptops. Research alias: `HW-S06`.

### S17 — Microsoft Surface configurations

[Live Surface Laptop comparison](https://www.microsoft.com/en-us/store/b/buy-surface-laptop).

**Evidence:** Current listed model configurations, including 16 GB entry memory and model-dependent storage. **Limit:** Mutable product listings are not prevalence data. The research used the opened live page rather than a conflicting search-index excerpt for an older 8 GB model. Research alias: `HW-S07`.

### S18 — Windows installation minimums

[Windows 11 requirements](https://learn.microsoft.com/en/windows/whats-new/windows-11-requirements).

**Evidence:** OS installation minimums, including 4 GB RAM and 64 GB storage. **Limit:** These are neither typical laptop specifications nor sufficient resource recommendations for Docker and local inference. Framework support requires its own deployment prerequisites and measured admission budget. Research alias: `HW-S08`.

## Deployment and isolation evidence

### S19 — Docker Model Runner inference engines

[Inference engines](https://docs.docker.com/ai/model-runner/inference-engines/).

**Evidence:** Documented llama.cpp engine and platform-specific acceleration routes, including Apple Silicon Metal. **Limit:** A broad engine capability table does not establish every host/driver combination or universal Windows CPU-only Model Runner support. Generic Linux containers on macOS must not be assumed to expose Metal. Research alias: `D-S03`.

### S20 — Docker Desktop terms

[Desktop license overview](https://docs.docker.com/subscription-billing/desktop-license/).

**Evidence:** Docker's summary of free and paid usage categories. **Limit:** Terms can change and eligibility depends on circumstances. Installation should link the current terms; this blueprint is not individualized legal advice and does not claim Desktop is free for everyone. Research alias: `D-S05`.

### S21 — Optional Compose model integration

[Models in Compose applications](https://docs.docker.com/ai/compose/models-and-compose/).

**Evidence:** Compose model declarations and integration with supporting platforms. **Limit:** Feature availability requires a compatible platform/version. The blueprint treats it as an optional adapter/profile, not a universally available baseline. Research alias: `D-S06`.

### S22 — Docker Desktop GPU and WSL2 paths

[GPU support](https://docs.docker.com/desktop/features/gpu/); [WSL2 backend](https://docs.docker.com/desktop/features/wsl/).

**Evidence:** Platform-specific Windows backend setup and GPU requirements. **Limit:** Windows WSL2/NVIDIA container acceleration is distinct from host Model Runner engines and macOS Metal. Qualify the actual host, backend, drivers, and resource configuration. Aliases: `D-S07`, `D-S08`, `docker-gpu`.

### S23 — Docker trust boundaries and container controls

[Engine security](https://docs.docker.com/engine/security/); [Compose container specification](https://docs.docker.com/reference/compose-file/container-spec/).

**Evidence:** Engine-control privileges and available container configuration controls. **Limit:** A container is not a complete defense against an unsafe configuration or privileged engine access. Proposed read-only mounts, dropped capabilities, bounded resources, and network restrictions must be verified on each supported backend. Aliases: `docker-security`, `compose-controls`.

## Language, data, and testing evidence

### S24 — Tokio blocking tasks

[spawn_blocking](https://docs.rs/tokio/latest/tokio/task/fn.spawn_blocking.html).

**Evidence:** Blocking-pool behavior and limits on aborting work after a blocking task starts. **Limit:** Async task cancellation is not proof that CPU work or a child process stopped. Framework cancellation, pool bounds, and subprocess termination require implementation and tests. Research alias: `tokio-blocking`.

### S25 — Rust coverage instrumentation

[Instrumentation-based coverage](https://doc.rust-lang.org/rustc/instrument-coverage.html); [unstable coverage options](https://doc.rust-lang.org/stable/unstable-book/compiler-flags/coverage-options.html).

**Evidence:** Compiler coverage instrumentation and toolchain-specific branch/condition options. **Limit:** Coverage denominators and available metrics depend on the toolchain and reporting configuration. Proposed thresholds are acceptance goals, not achieved coverage or proof of correctness. Aliases: `rust-coverage`, `rust-branch-coverage`.

### S26 — Python decimal arithmetic

[decimal documentation](https://docs.python.org/3/library/decimal.html).

**Evidence:** Decimal representation, precision, rounding, and conversion behavior. **Limit:** Decimal arithmetic alone does not choose the correct currency, rounding rule, unit, or overflow policy. The application's exact-money contract and provenance checks are explicit requirements. Research alias: `python-decimal`.

### S27 — Polars thread-pool control

[thread_pool_size reference](https://docs.pola.rs/py-polars/html/reference/api/polars.thread_pool_size.html).

**Evidence:** Thread-pool inspection and initialization-time thread-cap configuration. **Limit:** A thread cap is not a whole-system CPU or memory budget. Verify selected-version behavior before worker initialization and coordinate it with inference and other processes. Research alias: `polars-threads`.

### S28 — SQLite consistent backups

[Online backup API](https://www.sqlite.org/backup.html).

**Evidence:** Supported creation of consistent database backup snapshots. **Limit:** A database snapshot does not automatically include external artifacts, model files, secrets, or connector state. Backup manifests, restore procedures, and compatibility tests remain application responsibilities. Research alias: `sqlite-backup`.

### S29 — TypeScript strict optional and indexed access

[exactOptionalPropertyTypes](https://www.typescriptlang.org/tsconfig/exactOptionalPropertyTypes.html); [noUncheckedIndexedAccess](https://www.typescriptlang.org/tsconfig/noUncheckedIndexedAccess.html).

**Evidence:** Compiler checks for optional properties and potentially absent indexed values. **Limit:** Static types do not validate untrusted network, model, or persisted data at runtime. Boundary schema validation and authorization are separate requirements. Aliases: `ts-optionals`, `ts-indexing`.

## Optional future native adapters

These entries document possible later integration paths. They do not add a full native UI shell or native tool sandbox to the Docker/browser MVP scope.

### S30 — Tauri capabilities

[Capability documentation](https://v2.tauri.app/security/capabilities/).

**Evidence:** Capability scoping and the effects of combining permissions in a possible native shell. **Limit:** A native UI shell is optional; the required consumer setup helper does not imply Tauri adoption. Any future shell must receive its own threat model and integration tests. Research alias: `tauri-capabilities`.

### S31 — Linux Landlock

[Kernel userspace API documentation](https://docs.kernel.org/userspace-api/landlock.html).

**Evidence:** Kernel-supported restrictions and version-dependent capabilities for a possible native adapter. **Limit:** Availability and coverage vary by kernel/ABI; detecting partial support must not silently weaken advertised restrictions. This does not certify the Docker MVP's isolation. Research alias: `linux-landlock`.

### S32 — Windows AppContainer

[AppContainer isolation](https://learn.microsoft.com/en-us/windows/win32/secauthz/appcontainer-isolation).

**Evidence:** Windows resource-isolation concepts for a possible native adapter. **Limit:** Documentation is not a tested sandbox policy for these workers. Process launch, capability grants, filesystem access, networking, and supported Windows versions require a separate implementation gate. Research alias: `windows-appcontainer`.

### S33 — macOS App Sandbox

[App Sandbox entitlement reference](https://developer.apple.com/library/archive/documentation/Miscellaneous/Reference/EntitlementKeyReference/Chapters/EnablingAppSandbox.html).

**Evidence:** Apple's archived documentation on sandbox entitlements, inheritance, and XPC-related distinctions. **Limit:** This is historical primary documentation. A future native adapter must verify currently supported APIs, entitlement behavior, signing requirements, and actual restrictions on supported macOS releases. Research alias: `macos-sandbox`.
