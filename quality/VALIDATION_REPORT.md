# Validation report

## Stabilization of the Linux release

On 2026-12-05 the Linux release checks used a clean Ubuntu 24.04.5 LTS x86-64
KVM guest with 4 GiB of RAM, kernel 6.8.0-151-generic, Docker Engine 29.1.3,
and Docker Compose 2.40.3. The guest started with an empty image store.
The Ubuntu image passed Canonical signature and checksum verification.
After Docker installation, the guest firewall denied new off-device traffic
from the host and container workloads. Browser tests connected over loopback
through the test tunnel.

| Check | Observed result |
| --- | --- |
| Signed installation | The installer refused an altered detached signature and accepted the candidate signed with the disposable release key. Docker 29 imported all four images under their signed names. The Docker 28.5.2+dfsg4 and Compose 5.1.3 host also verified signed installation. |
| Update and rollback | On Ubuntu, the signed upgrade from the prior candidate to 1.0.0-rc.2 kept a saved task, a waiting run, and the exact MXN 3.50 report. Recovery reopened the same history with the old app in a new workspace. Removing the updated project's containers preserved its state volume. |
| `make package-preview-check` | The CI target signs and installs the archive with a disposable key. It verified the isolated spreadsheet import, optional evaluation catalog, read-only watched folder, scheduled run, restart, and backup restore into a fresh workspace. |
| Patched candidate on Ubuntu | The signed 1.0.0-rc.3 bundle paired, ran the spending example, and passed desktop and narrow Chromium accessibility checks. The worker returned MXN 0.09 from the value-only XLSX and rejected its cached-formula counterpart. Cold image loading exceeded the initial 90-second probe window. The app logged two background retry messages during the guest run and completed the sample and import checks in the same session. |
| Code assurance | The Rust workspace measured 96.61% line coverage. Nightly branch coverage was 900 of 992 (90.73%) for core and 339 of 374 (90.64%) for API. Chromium measured 94.68% of application lines and 99.09% of branches. Signed release preparation covered 81 of 82 Python lines (98.78%) and 23 of 24 branches (95.83%). |

The patched `1.0.0-rc.3` archive has SHA-256
`ebb0d9c0bb779e52d1be184f5a0c9d4c0a130d8a6fc58d986573efa35944a959`.
It carries the Debian Trixie runtime images with pinned zstd and OpenSSL
security updates. [Debian zstd update](https://security-tracker.debian.org/tracker/DSA-6657-1) ·
[Debian OpenSSL update](https://security-tracker.debian.org/tracker/DSA-6682-1)

The evidence directory contains a CycloneDX inventory and Trivy report per
image. With the advisory database updated on 2026-12-05 at 19:07 UTC, the scans
reported zero critical findings and zero high findings with an available fix.
The app had 46 high findings with no fix listed, and each Python image had 47.
These findings are inputs to the release review. Cargo Audit reported two
unmaintained dependencies, Chrono and Chrono-TZ. [RustSec Chrono advisory](https://rustsec.org/advisories/RUSTSEC-2026-0543.html) ·
[RustSec Chrono-TZ advisory](https://rustsec.org/advisories/RUSTSEC-2026-0555.html)

The source now uses Jiff 1.1.0 and the bundled IANA database for calendar
imports and repeats. Cargo Audit reported zero vulnerabilities and zero
warnings for the migrated lockfile. Tests covered daylight-saving changes,
leap seconds, saved repeats, and the browser flows. [Time-zone decision](../docs/adrs/ADR-019.md)

### Source verification after stabilization fixes

Idle dispatch now checks for pending work before taking a SQLite write lock.
A regression test holds a write transaction on a second connection and checks
that idle demo, task, and schedule dispatch can all return. The Chromium
harness stops its services before removing the temporary journal.
The Rust workspace reached 96.58% line coverage, with 90.64% branch coverage
in both core and API. Chromium reached 94.68% line and 99.09% branch coverage.

`make package-preview-check` rebuilt source at `305ec44` on Kali Linux
x86-64 with Docker 28.5.2+dfsg4 and Compose 5.1.3. It installed the disposable
signed bundle, verified a synthetic import totaling MXN 3.50, reopened the
result after restart, and ran a repeat from the connected watched folder.
The optional model downloader returned the two catalog candidates. A fresh
workspace restored the saved report from the stopped-state backup.

### Container advisory review

The high findings in the candidate's image scans cover 11 distinct advisories
across six Debian source packages. The rebuilt images reproduced those
findings using the same advisory database snapshot. The runtime review used
the image IDs in the signed manifest and the fixed Compose entrypoints.
Each service runs as UID 10001 with a read-only root, dropped capabilities,
and privilege gain disabled.

| Source package | Candidate runtime exposure |
| --- | --- |
| util-linux | The images contain mount and namespace utilities. The model downloader invokes a fixed `setpriv` command for child cleanup. The Compose launcher starts services directly with their designated entrypoints. [Debian util-linux tracker](https://security-tracker.debian.org/tracker/source-package/util-linux) |
| acl | `libacl1` is installed. The worker uses bounded file and socket access under its service UID. The Rust app's dynamic links are the C runtime, math, and GCC support libraries. [Debian ACL advisory](https://security-tracker.debian.org/tracker/CVE-2026-54369) |
| ncurses | The image probe found `infocmp`. The browser and worker entrypoints use the documented web and socket interfaces. [Debian ncurses advisory](https://security-tracker.debian.org/tracker/CVE-2025-69720) |
| perl | The images provide a Perl interpreter. The service entrypoints are the Rust app and Python workers. The advisory concerns Perl's `Archive::Tar` module. [Debian Perl advisory](https://security-tracker.debian.org/tracker/CVE-2026-9538) |
| sqlite3 | The Python images expose system SQLite 3.46.1 through the Python standard library. The packaged services delegate the journal to the Rust app, which bundles SQLite 3.54.1. [Debian SQLite tracker](https://security-tracker.debian.org/tracker/source-package/sqlite3) |
| systemd | The images contain systemd and udev libraries. The advisory applies to `systemd-homed`. Compose starts the app and workers using Docker's init process. [Debian systemd advisory](https://security-tracker.debian.org/tracker/CVE-2026-16742) |

The advisory reports remain part of the release evidence for the owner's
decision on residual exposure. Review and rescan the bundle selected for
publication.

### Local model comparison

Each profile completed three repeats of eight synthetic held-out cases per
language with the pinned llama.cpp b12972 backend and offline CPU execution.
The grades were identical across repeats. Peak memory is for the largest
waited child process.

| Evaluated profile | English correct | Spanish correct | Peak memory |
| --- | --- | --- | --- |
| Qwen2.5 1.5B Q4_K_M | 7 of 8 | 5 of 8 | 1,816,984 KiB |
| Qwen3 1.7B Q4_K_M comparison | 8 of 8 | 7 of 8 | 2,062,444 KiB |

The Qwen3 comparison used the ggml-org revision
`daeb8e2d528a760970442092f6bf1e55c3b659eb` and SHA-256
`d2387ca2dbfee2ffabce7120d3770dadca0b293052bc2f0e138fdc940d9bc7b5`.
The repository benchmark rerun reproduced the raw grades in both languages.
The offline audit recomputed all three passes and found one guessed answer on
a Spanish case that required abstention in every pass.
[Pinned comparison model](https://huggingface.co/ggml-org/Qwen3-1.7B-GGUF/blob/daeb8e2d528a760970442092f6bf1e55c3b659eb/Qwen3-1.7B-Q4_K_M.gguf)

The guarded run checked the same header evidence before each model call.
Each held-out pass called the model for one case per language and produced
one checked suggestion. It withheld suggestions for the other seven cases,
including the ambiguous Spanish case. Each language had three correct
abstentions and four withheld answers for fields outside the header policy.
The first guarded English run reached the 40-second deadline during
the Docker build. The retry staged the verified assets in memory and
completed all passes with the 40-second per-call limit. These results cover
the scoped header check and suggestions. Production agent workflows require
a supervised runtime and role and full-workflow qualification.
[Guarded evaluation command](../docs/DEVELOPER_WORKFLOW.md#prerequisites-and-commands)

### Real-user pilot

The release owner reported that testers completed all available workflows,
found them straightforward, and encountered zero issues. This is the owner's
report of workflow completion and ease of use. The owner confirmed Ubuntu
24.04 LTS on x86-64 with Docker as the initial supported environment and
GitHub Releases as the download channel.

### Stable release decision

The release owner scoped version 1.0 to English-speaking users. The release
matrix audits the English reports and the role and workflow evaluations use
English. In the English column-mapping tests, Qwen3 scored 8 of 8 on each
held-out pass. Both catalog candidates guessed on an English case where
abstention was required.

The candidate remains at release-candidate status. Production publication
requires the owner's release signing identity and review of the applicable
supply-chain findings. Production agent workflows still require supervised
execution and role and workflow qualification. The Linux VM verifies
the tested Docker tuple. Other environments and hardware tiers need their
own evidence before being advertised.
[Pilot procedure](../docs/engineering/RELEASE_OPERATIONS.md#observe-the-first-pilot) ·
[Acceptance matrix](../docs/ACCEPTANCE_MATRIX.md)

## Linux 1.0.0-rc.1

The release candidate was tested on Kali GNU/Linux Rolling (x86-64, kernel
6.16.8+kali-amd64), with Docker Engine 28.5.2+dfsg4 and Docker Compose 5.1.3.
The checks used bundled synthetic files and disposable state.

| Check | Observed result |
| --- | --- |
| `make rust-check` | 222 tests passed, including migrations from journal versions 15 and 16, exact spending and invoice calculations, and publishing and reviewing dated results. Formatting and Clippy passed. |
| `make rust-coverage` | Stable instrumentation covered 10,742 of 11,119 Rust workspace lines (96.61%). |
| `make rust-branch-coverage` | Core covered 7,572 of 7,822 lines (96.80%) and 900 of 992 branches (90.73%). API covered 3,170 of 3,297 lines (96.15%) and 339 of 374 branches (90.64%). |
| `make ui-preview-check` | Twelve contract tests covered 100% of lines and 99.51% of branches. Chromium end-to-end coverage was 94.68% of application lines and 99.09% of branches. Model download controls covered 97.84% of lines and 100% of branches. Chromium checked saved spending mappings, run comparisons, calendar imports and pasted notes, review status and dated results. |
| `make check demo coverage` | 286 specification tests passed. The demo matched its checked-in result. The specification harness covered all 219 lines and 126 branches in its scope. |
| `make fixture-worker-coverage` | The measured Python component scopes each covered at least 98.73% of lines and 95.00% of branches. |
| `make browser-imports-check` | The browser verified exact results from isolated CSV and XLSX imports, rejection of malformed inputs, recovery of an interrupted import, and report and draft downloads after restart. |
| `make preview-storage-check` | A full filesystem refused new work and paused writes. After space was freed, the import summary committed without a second broker request. |
| Docker bundle smoke | The packaged UI paired, ran the Today sample, and passed desktop and narrow Chromium accessibility checks. Compose ran the isolated spreadsheet worker and preserved results across restart. A scheduled task used a file from the explicitly granted folder. The optional downloader exposed the pinned evaluation catalog. |
| Packaged upgrade and backup restore | Upgraded the previous Linux preview in a disposable Compose project. The saved task, waiting run, and verified MXN 3.50 report survived. The previous app reopened the pre-upgrade backup in a fresh Compose volume and returned the same history and results. |

The archive `oouu-1.0.0-rc.1-linux-x86_64.tar.gz` passed a checksum and extraction
check against its manifest and the four saved image IDs. The extracted launcher
passed the Chromium sample and accessibility checks again. The archive SHA-256 is
`7b5c45dd8e6942d1c221e52eec26bd675e5d5440c94f2ee44de09d98950cc17f`.

Stable 1.0.0 still requires a signed distribution and tested update path,
qualification on clean supported hosts, and usability and recovery evidence
from an invited pilot. The two downloadable CPU models remain evaluation
candidates. They guessed on missing or ambiguous evidence during held-out
tests. Production agent workflows still require model qualification and a
supervised runtime. [Release gates](../docs/ROADMAP.md#6-release-gate-ownership) ·
[Release operations](../docs/engineering/RELEASE_OPERATIONS.md#8-pilot-and-general-availability-gates)

## Local browser developer preview

| Check | Observed result |
| --- | --- |
| `make rust-check` | 156 tests passed. Formatting and Clippy checks passed. The watched setup path rejected truncated and oversized startup frames, served a valid report before the launcher pipe closed, and released the journal after closure. A download starts only for a pinned candidate through a paired, same-origin, bodyless POST. |
| `make rust-coverage` | Stable instrumentation measured 5,845 of 6,013 lines (97.21%) across the workspace. |
| `make rust-branch-coverage` | Core measured 4,015 of 4,132 lines (97.17%) and 474 of 520 branches (91.15%). API measured 1,830 of 1,881 lines (97.29%) and 212 of 232 branches (91.38%). The CSV snapshot verifier covered all 100 lines and 28 branches. |
| `make fixture-worker-coverage` | 271 Python tests passed. The pinned transfer covered 59 lines and 24 branches, verified model storage covered 123 lines and 26 branches, and model setup covered 32 lines and 6 branches. All three measured 100% lines and branches. The worker covered 470 of 471 lines and 151 of 152 branches. The Docker harness covered 562 of 563 lines and 125 of 126 branches. The guided mapping covered 97 of 98 lines and 19 of 20 branches. The sales launcher covered 90 of 90 lines and 12 of 12 branches. The browser import broker covered all 85 lines and 14 branches. The import lease covered 132 of 132 lines and 24 of 24 branches. The CPU harness covered 479 of 482 lines and 112 of 116 branches. The evidence audit covered all 173 lines and 52 branches. |
| `make fixture-worker-check` | Docker verified the configured limits before starting the worker. The isolation probe and exact CSV and XLSX results passed. Docker reported an OOM kill after the synthetic allocation began in a disposable 32 MiB container. |
| `make ui-preview-check` | Eleven contract unit tests passed with 100% lines and 99.50% branches. Chromium measured 97.83% of application lines and 98.63% of branches. The download controls covered 97.59% of lines and 100% of branches. Chromium exercised failure recovery, pause, resume, and verification of saved files. The downloaded sales draft matched the display, and the report and draft stayed available after a storage refusal. |
| `make browser-imports-check` | The baseline rerun and the combined setup and import run passed after two earlier timeouts before the crash checkpoint. Killing the launcher closed the loopback service. Restarting with the same private state directory reaped the abandoned worker and released its memory reservation. The paired recovery session showed the interrupted receipt, model download controls, and spreadsheet import. A second restart reopened the mapped CSV summary after removal of the selected file and reproduced its report and email draft byte for byte. The XLSX draft preserved the `Sales` worksheet and row range from the report. Both reports totaled MXN 0.09. Chromium verified rejection of a cached-formula workbook and a CSV with ambiguous headings. |
| `make demos` | Reports from all seven bundled examples contained the expected inputs and source digests. |
| `make sales-import` | On Linux x86-64, the selected Spanish-heading CSV returned MXN 0.09, the exact source digest, and three verified original headings. Earlier runs returned MXN 3.50 for the canonical CSV and MXN 0.09 for the value-only XLSX, and rejected the cached-formula workbook. |
| `make preview-preflight` | The local engine reported support for the preview's memory, swap, CPU and process limits. Its reported capacity covered the 128 MiB worker envelope and the 256 MiB Compose envelope. The Compose plugin reported version 5.1.3. |
| `make browser-setup` | Chromium paired on Linux x86-64 and displayed the verified storage write, Docker's reported engine capacity, and the 128 MiB import-worker requirement. With a missing Docker socket, Chromium focused the setup heading, displayed a recovery action, and kept the bundled demos available. A synthetic blocked storage check hid the import command even when Docker passed. The API required pairing and rejected foreign origins. |
| Local CPU evaluation setup | Chromium displayed both pinned candidates with exact byte sizes and license IDs even with the Docker socket missing. Synthetic observations exercised cgroup limits, unavailable Linux memory, and constrained model storage. The browser rendered the catalog using only the local service. |
| Live catalog downloads | In Chromium on Linux x86-64, a new 0.5B download paused with 15,599 bytes staged, resumed to 491,400,032 bytes, and matched the pinned SHA-256. A fresh setup session verified the saved file in place. The 1.5B resume began with all but 4 MiB of the public model staged and verified all 1,117,320,736 bytes. Both checks used temporary model directories outside the repository. |
| `model_candidate --candidate PROFILE` | The CLI listed both pinned manifests and rejected empty artifact streams with the selected profile's expected length. It rejected unlisted profiles and duplicate options. Synthetic unit cases exercised SHA-256 verification. |
| `python3 -m scripts.launch_preview --preflight` | On Linux, the demos, imports and Compose modes committed a disposable SQLite WAL transaction and bound loopback. Import and Compose checks reported the corresponding Docker resource envelope. On the 1 MiB test filesystem, preflight and a fresh API startup reported how to free space. The preflight passed again once space was available. |
| `make preview-storage-check` | A private 1 MiB Linux filesystem returned `ENOSPC`. The API refused admission with HTTP 507 for demo requests and retained imports, then accepted the same keys after space was freed. A fault at the demo's final write paused its dispatcher and allowed one linked retry after recovery. With a synthetic broker, an accepted import kept its receipt running until space was freed, then returned its verified report and draft after a single worker request. |
| `sales_fixture copy-state` | Recovered committed WAL rows, verified reports and the latest import receipt into a fresh directory. The tests refused an active writer, a corrupt blob, a corrupt import summary and an invalid journal. |
| `make compose-preview-check` | An initial Docker memory probe failed. The probe succeeded in isolation and the Compose check passed on rerun. Both services passed resource and reservation checks and exited with networking disabled on Linux x86-64 with Docker Engine 28.5.2+dfsg4 and Compose 5.1.3. A fresh core container obtained its own reservation and replayed the saved preview after project removal. |
| `make model-candidate-benchmark` | A Linux CPU evaluation ran 20 synthetic cases in an isolated network namespace. It completed in 34.9 seconds and graded 13 of 20 correct, including 5 of 8 held-out cases. [Recorded benchmark](linux-model-candidate-benchmark.json) |
| `make model-candidate-benchmark` with the 1.5B profile | The reference candidate reproduced 17 of 20 correct and 7 of 8 held-out on the same corpus in two offline runs. The recorded command took 57.2 seconds and measured 1,813,712 KiB peak RSS for the largest child process. [Reference benchmark](linux-model-reference-benchmark.json) |
| Bounded CPU completion | Synthetic child processes exercised both byte limits, deadlines with pipes open and closed, and process-group termination. The pinned 0.5B candidate returned `cherry` in the offline smoke check. Its offline benchmark reproduced 13 of 20 correct, including 5 of 8 held-out, with the stream limits recorded in the report. |
| Verified CPU artifacts | The pinned 0.5B and 1.5B profiles reproduced every case outcome with staged copies in separate offline runs. The 0.5B profile scored 13 of 20 with 5 of 8 held-out correct in 32.2 seconds. The 1.5B profile scored 17 of 20 with 7 of 8 held-out correct in 68.1 seconds. Source-replacement tests verified that execution used the staged artifacts. A 1 MiB temporary filesystem stopped staging with a storage error and the evaluator cleaned its workspace. |
| Guided CPU sales fixture | The 0.5B profile proposed the amount column in an offline namespace. The test confirmed the proposal through the command-line prompt and the Rust driver produced an MXN 10.00 total and an unsent draft. |
| Guided header review | Tests withheld proposals for missing, ambiguous, or conflicting header evidence and rejected invalid fixture headers before loading the backend. The pinned 0.5B profile agreed with the amount header and produced the MXN 10.00 draft after explicit confirmation. A blank response ended the run before producing a draft. |
| `make cpu-isolation-check` | A synthetic completion reported only loopback in a fresh namespace, retained the caller's user ID, and inherited its workspace lease. The launcher refused a stale evaluator PID. After killing a live evaluator, the completion exited within three seconds. The next evaluation reclaimed its staged files and preserved the concurrent workspace. |
| CPU recovery on a full filesystem | A private Linux tmpfs used all four inodes while an evaluator held a synthetic model. After killing the evaluator, the next run reclaimed its workspace and staged a new model on the same filesystem. |
| Pinned CPU workspace recovery | After killing an evaluator with a staged 1,117,320,736-byte model, the next evaluation reclaimed the copy and preserved the concurrent workspace. The original model still matched its pinned SHA-256. Both pinned profiles reproduced every case from their recorded offline benchmarks. |
| CPU launch regression | The direct smoke and guided commands passed with the isolated 0.5B profile. With the evaluator lifetime check in place, the offline 0.5B and 1.5B profiles reproduced all cases from their recorded benchmarks, with 13 of 20 and 17 of 20 correct and 5 of 8 and 7 of 8 held-out correct, respectively. |
| Column-mapping validation | Tests rejected missing corpus splits before model loading, duplicate queries with reordered columns, and model replies with duplicate JSON keys. The 0.5B offline benchmark reproduced all 20 recorded outcomes. The guided fixture produced the exact MXN 10.00 total and an unsent draft after confirmation. |
| Held-out repeatability | Each pinned candidate ran three passes of the eight held-out cases. Every pass had the same outcomes. The 0.5B profile scored 5 of 8 and picked a sales total when asked for a missing date. The 1.5B profile scored 7 of 8 and selected one of two ambiguous currency columns. Both runs recorded the prompt and grammar digest `248e7cbb75596bf0116226d1aeffbdc5ec4d32e2f9155bbdbcd8d9f80a1f92c1`. |
| Spanish column mapping | On Linux x86-64, the 0.5B profile scored 10 of 20 and the 1.5B profile scored 14 of 20. The held-out scores were 2 of 8 and 5 of 8 on both passes. Both profiles guessed on the missing refund, ambiguous currency, and missing date cases. The reports recorded the prompt and grammar digest `f66999189341020b63b6fc6b559a75af6a4cb1e3c93dc1ab74d4c3bc24a31ad5`. [Spanish corpus](../examples/evals/sales-column-mapping.es.v1.json) |
| Header evidence comparison | Both pinned profiles reproduced their raw results on the English and Spanish corpora. The review covered 8 of 20 English cases and 7 of 20 Spanish cases per profile. Across the four runs it withheld all 12 wrong proposals in that subset and retained all 16 correct proposals. The concurrent 1.5B attempt hit a completion deadline and emitted no report. Both reference runs completed on a sequential retry using local temporary storage and the same 40-second limit. |
| `make model-evidence-check` | The audit verified a synthetic two-pass Spanish report and refused changed pins, missing trials, and inconsistent grades. It reproduced the saved English held-out scores of 5 of 8 and 7 of 8 and identified the missing-date and ambiguous-currency guesses, respectively. Both historical records lacked current input pins and were marked incomplete. |
| Matrix evidence audit | The CLI audited all four synthetic candidate and language combinations with three held-out passes each. It reported missing combinations, short runs and missing pins as incomplete, and rejected duplicates, oversized reports and named pipes. |
| Git review policy | Eight unit and end-to-end tests passed with 100% line and branch coverage. |
| Source packaging | The archive passed ZIP integrity, allowlist, length and SHA-256 checks for 246 files. |

Chromium paired with the loopback service, displayed the exact synthetic MXN total and unsent draft, showed an error when Rust rejected an altered artifact, and requested cancellation of a stalled fixture worker. It also ran all seven examples, retried an accepted request after losing its response, and reopened the original history and source digest in a fresh browser session from a state copy. The pairing and review screens passed automated accessibility checks, including the review screen at a narrow viewport.

Workflow lease tests used temporary SQLite journals to reject a superseded generation, roll back an unsuccessful claim or retirement, and preserve a cancellation when the lease expired. The driver closed the stalled worker's socket and recorded a completed selection and an interrupted summary. After killing a separate fixture driver, recovery retired the saved lease and completed the next queued demo under a newer generation. A schema 6 journal migrated and retained its pending demo.

The retry tests verified that a failed admission left the interrupted run and queue intact. The paired API accepted one follow-up for a matching interrupted demo. Chromium dropped the first acceptance response, retried the same request, opened the completed report, and verified its source-run link after restoring a state copy.

SQLite page limits forced errors while saving a demo request, a step outcome, and a terminal run. Recovery preserved completed steps, interrupted the unfinished attempt, and resumed the queued job. Chromium checked both the admission message and the pause reported in run history. The Linux filesystem test kept the session and earlier reports accessible through recovery.

Startup tests occupied a loopback port, held the state writer lock, and opened a journal with a future schema version. The preview returned an actionable error in each case. The state opened after the lock was released, and the future schema version remained intact.

The memory probe ran inside the local Docker engine with no mounted files. Boundary tests refused an insufficient or unusable sample before worker provisioning. An admission test verified that an inherited lock descriptor still held the lock after the launcher closed its copy. With a simulated available-memory reading for one worker, an abandoned worker's reservation deferred a second browser session's import. Chromium reopened the low-memory receipt after refresh and verified a retry in the same session after recovery removed the abandoned worker. A separate journal test restored a low-memory receipt from backup and committed the next verified summary.

The deterministic import test recovered a lost upload response using the original receipt key, reopened the verified result on refresh, handled oversized selections and worker failure, and passed automated accessibility checks at a narrow viewport. Chromium verified that an admission refusal left the selected file ready to resubmit and that the notice for a delayed write kept the receipt available to check. The Docker check used a long state path containing spaces and a comma. After shutdown the state directory held the SQLite database, its lock file and an empty worker scope.

The earlier Linux isolation checks verified exact CSV and XLSX results, rejected cached formulas, and replayed a saved sales draft in a fresh core container. [Worker container results](linux-worker-container-smoke.json), [Compose baseline](linux-compose-preview-smoke.json)

Rust branch coverage uses a pinned nightly instrumentation toolchain. Runtime code builds and runs with the pinned stable toolchain. Production worker scheduling and recovery, model qualification, guided setup on supported platforms, signing and update recovery, and the real-user pilot remain release gates. [Release roadmap](../docs/ROADMAP.md)

## Pinned Linux CPU evaluations

On 2026-12-05, each run verified the pinned llama.cpp and GGUF bytes and completed 20 synthetic cases followed by two further passes over the same eight held-out cases. The evaluator and completions used loopback-only Linux network namespaces. Durations cover the entire benchmark including staging. Peak RSS describes the largest waited child process.

| Candidate | Corpus | Initial score | Correct on each held-out pass | Guesses where abstention was required, per held-out pass | Elapsed | Peak child RSS | Report |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 0.5B | English | 13/20 | 5/8 | 1/3 | 68.056 s | 622,116 KiB | [English report](model-eval/0.5b-en.json) |
| 0.5B | Spanish | 10/20 | 2/8 | 3/3 | 80.754 s | 612,628 KiB | [Spanish report](model-eval/0.5b-es.json) |
| 1.5B | English | 17/20 | 7/8 | 1/3 | 174.449 s | 1,814,668 KiB | [English report](model-eval/1.5b-en.json) |
| 1.5B | Spanish | 14/20 | 5/8 | 3/3 | 238.129 s | 1,828,080 KiB | [Spanish report](model-eval/1.5b-es.json) |

The original evidence audit verified current input pins and grades for all four reports. The version 1.0 release matrix checks the two English reports. Held-out observations stayed identical across the three passes of each run. Header review applied to 46 of the 144 historical trials, including repeats. Within that subset it withheld all 18 wrong proposals and retained all 22 correct ones. Both profiles remain evaluation candidates.

On the same host, the guided 0.5B fixture offered the supported amount header and produced an exact MXN 10.00 total and unsent draft after confirmation. A second run declined confirmation and produced no preview. The CPU isolation check passed namespace, evaluator-termination and workspace recovery scenarios.

## Initial blueprint baseline

**Date:** 2026-12-03. **Status:** delivered blueprint checks passed.

### Scope

Only the delivered documents, schemas, synthetic examples, and Python specification harness were verified. No production Rust framework, browser UI, Docker service, local model, XLSX engine, or real email connector has been implemented or tested in this package. Results below must not be represented as framework coverage, model quality, or production-readiness evidence.

### Executed checks

| Check | Observed result |
| --- | --- |
| Clean local bootstrap | `make bootstrap` created a virtual environment and installed the pinned direct development requirements successfully. |
| Python syntax | `make lint` passed for tools, scripts, and tests. |
| Specification tests | 92 unittest methods passed, zero failures, zero errors, zero skipped tests; parameterized cases include 245 deterministic Decimal-oracle datasets. |
| Harness statement coverage | 213 of 213 executable statements in `tools/spec_harness.py`: **100%**. |
| Harness branch coverage | 124 of 124 measured branches in that file: **100%**, zero partial branches. |
| JSON Schema / examples | Three Draft 2020-12 schemas validated and four example documents passed their assigned schemas and semantic checks. |
| Workflow examples | Valid topological order; strict-offline draft has no external connector; email example requires static approval ancestry. |
| Model fixture | Synthetic manifest rejected by the production-mode metadata admission check. No actual model was installed. |
| Residency fixture | Hypothetical serial peaks of 3,584 / 5,632 / 3,328 MiB were calculated as expected. These are arithmetic fixtures, not measured model memory. |
| Exact calculation demo | Four synthetic MXN amounts summed exactly to `10.00`; output explicitly records no inference and no email. |
| Planning structure | 18 epics, 90 stories, 226 dependency edges, 8 RFCs, and 14 ADRs checked. No unresolved story dependencies or cycles. |
| Documentation | Markdown fences and local links checked; current counts are in the machine-readable blueprint report. |
| Future-product targets | Rust, worker, UI, model benchmark, and Docker checks each returned the expected blocked exit status instead of a false success. |

Measurement environment: Linux execution environment, Python 3.12.16, coverage.py 7.18.0, and jsonschema 4.26.0. The final commands were rerun using the new project virtual environment. Rust/cargo and Docker were not available; no runtime code or release images exist to test with them in this blueprint.

### Evidence

- [Test results](test-results.json)
- [Coverage summary with denominators](coverage-summary.json)
- [Detailed coverage data](coverage.json)
- [Blueprint/schema/link/backlog checks](blueprint-checks.json)
- [Synthetic calculation output](demo-result.json)
- [Future-target failure checks](future-target-checks.json)
- [Test source](../tests/test_spec_harness.py)

### Important limitations

The harness validates a small contract subset. A valid DAG approval ancestor does not authenticate a person or bind a live MIME message. A metadata record does not prove artifact provenance or license compliance. A memory sum does not measure a real model or guarantee allocator behavior. The state-transition tests do not implement SMTP, TLS, recipient acceptance, or durable storage. The exact-money function processes canonical strings from one declared currency; it is not a general spreadsheet engine.

No model evaluations, GPU/CPU benchmarks, Docker isolation tests, hardware qualification, browser accessibility tests, live XLSX recalculation, real-email submission, mutation tests, or penetration tests were executed. Those remain explicit roadmap gates. The proposed future-component coverage thresholds are documented separately in [the test strategy](../docs/engineering/TEST_STRATEGY.md).

The source archive is generated with a file inventory and SHA-256 digests, omits environments/caches/model weights and private-data directories, and is checked for ZIP integrity during packaging. Rebuilding uses the same source checks; distribution remains an engineering blueprint rather than an installable consumer application.
