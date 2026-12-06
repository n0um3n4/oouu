# Packaging, release and operational readiness

Status: proposed delivery policy. This blueprint does not ship a finished agent runtime or a verified production deployment. Last reviewed: 2026-12-03.

## 1. Release shape

Distribute a versioned Docker Compose package with pinned Linux images and a localhost TypeScript browser interface. The UI exposes agents, tasks/workflows, run status, evidence, drafts, model selection, resource status and recovery actions. The CLI remains useful for development, diagnostics and advanced users but is not the only consumer interface.

Installation must not require users to install Rust, Python, Node, inference libraries or developer tooling on the host. Docker/compatible prerequisites still exist and must be explained honestly. A thin signed consumer launcher/helper is required: it checks prerequisites, applies approved fixed Compose templates, pairs and opens the browser, and exposes start/stop and diagnostics. It must not silently accept third-party terms, broaden OS permissions or change engine memory limits. A full native shell remains optional.

The first release uses pre-provisioned, capability-specific workers with one job per materialized inbox/output slot and no whole-artifact-store mounts. Revoke/clear each slot after its process tree is reaped. A pre-provisioned Rust inference supervisor exposes only authenticated catalog-profile load/probe/lease/unload/cancel calls, launches pinned llama-server processes, and accepts no arbitrary executable/arguments. No application service receives the Docker socket or arbitrary container-management API. The required trusted local launcher applies fixed signed templates; its authorization boundary is documented separately.

## 2. Support matrix and release claims

Publish exact tested tuples, not only the phrase cross-platform. A tuple includes host OS/version, architecture, engine/Desktop version, Linux VM/WSL mode, container image architecture, backend mode and GPU configuration when applicable.

| Host family | Baseline lane to qualify | Additional lane requiring separate evidence |
| --- | --- | --- |
| Windows x86_64 | Supported Linux-container engine/VM mode; CPU inference | WSL 2 NVIDIA inference; optional host inference |
| macOS Apple silicon | Native arm64 Linux containers; CPU inference | Authenticated native host llama.cpp/Metal or approved Model Runner adapter |
| Linux x86_64 | Supported Docker Engine, preferably tested rootless mode; CPU inference | NVIDIA/other supported GPU backend; Docker Desktop VM |
| Windows ARM64, macOS Intel, Linux ARM64 | Explicit qualification before advertising support | All acceleration and packaging modes independently qualified |

This is a proposed initial matrix, subject to the hardware and installation spike. Do not claim an architecture is supported solely because a multi-architecture image builds. Do not treat x86 emulation on ARM as the performance baseline.

Docker documents distinct VM resource modes and Windows GPU passthrough requirements. [O1] Ordinary Linux containers on macOS must not be presented as automatically using Metal. Any native inference adapter changes the trust boundary and requires endpoint authentication, approved local-address checks, cancellation, version compatibility and network tests.

If one advertised platform fails a required gate, either delay that platform or label its availability precisely as preview with the unsupported capabilities disabled. Do not describe a Linux-only internal alpha as a general-user cross-platform release.

## 3. First-run flow

1. Check supported engine/Compose mode, architecture, available disk, mounted directories, loopback port availability and basic isolation controls.
2. Pair the browser securely with the local core; reject unauthenticated races and remote origins.
3. Ask which task the user wants to perform and which local files/folder roots it may use.
4. Offer automatic per-agent/task model recommendation or guided choice. Both show role and end-to-end qualification, license, size, hardware constraints and a plain-language reason. Explain when different agents share an identical model or use specialized smaller models.
5. Distinguish host RAM from VM/container limits. Explain serial model swaps on constrained machines and multiple residency only when measured aggregate peaks fit. Present switch latency and task/context limits; do not silently substitute an unqualified smaller profile.
6. Confirm a model download or allow verified local import. Show progress, pause/cancel, space required and resumable failure handling.
7. Run a short local capability probe and a bundled synthetic demonstration. Refuse unsupported tool behavior rather than hiding it.
8. Open the agents/tasks interface with a ready-made static typed DAG for spreadsheet-to-report-to-email-draft work and bounded agent subloops. Dynamic subgraphs are deferred. Email sending remains a separately configured connector/policy.

The user should not need to know a model architecture or quantization code to complete the default path. Advanced details remain available for informed choices. Never use a remote model silently when the local probe fails.

## 4. Release artifacts and provenance

Produce image manifests/digests, versioned Compose configuration, schema definitions, migration metadata, checksums/signatures, dependency inventory/SBOM, license notices, vulnerability assessment and the evidence bundle described in TEST_STRATEGY.md. Record source commit and toolchain for every first-party binary and adapter.

Pin source dependencies and release images. Treat inference backend, Python environment, browser assets, schemas and prompts as versioned artifacts. A release can change behavior without changing Rust code, so prompt/tool/template versions belong in the changelog and run history.

To prepare a signed Linux candidate, build the offline bundle with
`make package-preview`, then run `python3 -m scripts.package_release BUNDLE OUTPUT
--signing-key KEY`. Use the release operator's externally managed signing key.
Distribute `deploy/install-oouu` and a trusted OpenSSH allowed-signers file through
the publisher's trusted channel. The file lists the principal `oouu-release` and
its current release public keys. The archive and its detached signature can be
downloaded separately. Run `install-oouu TRUSTED_SIGNERS ARCHIVE SIGNATURE NEW_FOLDER`
before launching the app. Verify with a test key in development.
[Release archive decision](../adrs/ADR-018.md)

For GitHub downloads, attach the original archive and its `.sig` to a release
whose tag matches the bundle version, with an optional `v` prefix. Run
`bash deploy/install-oouu --github TRUSTED_SIGNERS NEW_FOLDER [TAG]` to download
and install the signed bundle. Omit the tag to use GitHub's latest release.

Do not bundle model weights by default. A reviewed catalog carries source, license, immutable revision, hashes, quantization/template provenance, measured qualification and minimum tested resource profile. A public URL alone does not authorize redistribution or commercial use. If redistributing a model later, record the explicit license basis and required notices.

Include a manifest of tested runtime prerequisite versions and an upgrade policy. Dependency updates are deliberate changes with compatibility/evaluation tests. Running workflows remain pinned to compiled ordered fallback chains; each selected attempt profile is recorded and re-admitted before escalation. Profiles outside the chain require a revised plan. Do not fetch mutable latest versions during startup or an offline workflow.

## 5. State, backups and updates

Persist control state and artifact metadata in a named local volume or a documented supported local filesystem. Model storage can be separately selected, including an external drive. Keep credentials, logs, data artifacts and model cache distinct so backup and deletion policies can be understood.

Back up SQLite through a supported consistent mechanism and include required artifact references, schemas and encryption-key recovery instructions. Copying only a live main database file can omit uncheckpointed WAL state. SQLite's backup API is designed to create consistent database snapshots. [O2]

For the developer preview, stop the launcher and use `sales_fixture copy-state` to save the journal and verified reports to a fresh private directory. Copy that backup into a separate directory for recovery, then pair a new browser session and check the restored history. A restored bundled-demo session can resume pending demo requests recorded in the snapshot. [Preview backup commands](../DEVELOPER_WORKFLOW.md#back-up-preview-history)

Before update: stop new dispatch, record active work, complete or safely interrupt bounded operations, classify unknown external effects, check free space, take a verified backup and validate the migration path. Apply schema changes atomically where possible; migrations must be restartable and tested from every supported prior version.

The Linux state helper prepares updates and recovery using a separate Docker
workspace. Stop oouu and run `oouu-state backup INSTALLATION NEW_BACKUP`. The
backup directory contains the stopped state, source version, and checksums.
Use the optional workspace name argument if the launcher started a named
workspace. Keep the backup private because it contains saved work.

Verify and install the new signed bundle into a new folder. Run
`oouu-state upgrade NEW_INSTALLATION BACKUP` and use the start command it prints
from that new folder. Opening this workspace lets the new release migrate its
copy of the state. Inspect the results before using the new workspace for daily
work. Stop the upgraded workspace before switching back. With the matching old
installation, run `oouu-state restore OLD_INSTALLATION BACKUP` to open the backup
in a fresh workspace. Post-update work is still available in the upgraded
workspace. Keep both workspace names until recovery has been confirmed.

Rollback can restore software only when its data schema and protocol remain compatible. Otherwise restore a verified backup through an explicit recovery operation. Never run an older binary against a newer schema and hope it works. Approved sends must not be replayed merely because application files were rolled back.

Strict-offline mode permits authenticated local IPC and private Compose service networking but forbids off-device application egress, including update checks. Online update checks are explicit or governed by an accepted policy. Update metadata and downloaded artifacts are verified before activation. Users can inspect versions and disable future checks. A security notice must not become a remote command channel.

## 6. Everyday operational controls

The UI provides pause/resume, cancel, disable connector, revoke automatic policy, stop new runs, inspect pending/unknown effects, change resource profile, free safe cache, export logs and restore from backup. Controls describe what they actually stop. An accepted email cannot be recalled by killing the local worker.

Expose health for the core, inference backend, workers, database, artifact storage and connectors. Health checks distinguish liveness from readiness: a responding server with an unloaded/incompatible model is not ready for an agent task. Do not perform data-bearing model calls or outgoing mail in health checks.

Retry only classified transient failures within limits. For effects, authorization binds to the unchanged logical operation; a proved pre-submission retry may reuse it while scope/expiry/revocation checks pass. An UNKNOWN send is not automatically retried. SMTP must accept every recipient at RCPT before DATA; otherwise abort the attempt without a partial send. Verified remote TLS is mandatory with no plaintext downgrade; plaintext is restricted to a controlled local test sink. Show actionable errors for missing files, disconnected drives, insufficient space, invalid credentials, unsupported formulas, container resource limits and unavailable model capabilities. A model cannot repair these by installing software, changing permissions or sending data remotely.

Collect local operational metrics: queue age, active/reserved resources, step/run latency, retries, cancellations, memory pressure, artifact/disk usage, unknown outbox count and task-quality feedback. Keep detailed content capture separate and off by default. Rotate logs and enforce retention before disk exhaustion.

Stop idle workers and manage model residency through the shared memory-aware pool. Unload unleased idle profiles according to policy; reuse identical qualified instances when beneficial. Show loading/switching/queued status and retain fairness across task profiles. Docker VM/resource behavior must be included in idle power testing; stopping a task may not stop every engine/background process. Docker documents resource-saving behavior and VM settings that vary by mode. [O1]

## 7. Incident and recovery runbooks

| Incident | Immediate response | Recovery evidence |
| --- | --- | --- |
| Out-of-memory or model crash | Stop new admission; preserve durable run; lower eligible resource profile | Consistent state; incomplete outputs not published |
| Disk full | Stop artifact production/downloads; preserve control-state access | Space reclaimed through referenced-artifact-safe cleanup |
| External drive removed | Stop accesses and mark model/source unavailable | Correct drive identity and artifact hashes after reconnect |
| Suspected unauthorized action | Disable affected connector/capability; preserve minimal audit evidence | Scope reconstructed; issue fixed; regression test added |
| Email acceptance uncertain | Freeze automatic retry for that operation | Provider reconciliation or explicit user decision recorded |
| Database or migration failure | Stop writes; preserve original files; restore verified copy | Integrity checks and application invariants pass |
| Compromised upstream artifact | Mark tuple ineligible; stop new runs; offer verified rollback | Artifact inventory and affected-run list reviewed |
| Browser/UI exposure mistake | Stop the published service and revoke session tokens | Loopback/auth/origin tests pass before reopening |

Support bundles are generated locally, previewed and explicitly shared. They contain versions, sanitized events and relevant configuration; they exclude private files, message bodies, credentials and prompts unless the user individually selects them. Provide a way to reproduce a failure with synthetic replacements.

## 8. Pilot and general availability gates

An internal alpha proves a complete synthetic vertical slice. Consumer M3 exposes drafts and a local test sink only. Real external mail belongs to M4 after UNKNOWN/reconciliation, all-recipient acceptance and verified-TLS gates pass. A limited pilot adds real, authorized tasks, actual users, observed failures and operational feedback. General availability requires all claimed platform modes to pass correctness, sandbox, recovery, accessibility, resource and update gates.

The release review checks:

- All in-scope critical scenarios and coverage gates pass, with actual reports and denominators.
- Each advertised per-agent model profile passes its English role evaluation on the claimed hardware tier and mode. Every offered composed workflow passes English end-to-end evaluation. Serial switching, optional multiple residency, fairness and aggregate peak accounting are tested.
- Arithmetic and output provenance are verified independently of model prose.
- The required thin launcher and complete first-run path are usable by non-developers on clean supported systems.
- Strict-offline execution blocks off-device egress while permitted local communication works; browser security and effective worker restrictions are demonstrated.
- SMTP accepted/failed/unknown states and policy revocation are understandable and tested; mixed RCPT results abort before DATA, and remote TLS cannot downgrade.
- Memory, latency and battery findings are reported with hardware/settings, including limitations.
- Backup, migration, rollback, uninstall and interrupted-update recovery are demonstrated.
- Known limitations are visible in the product and release notes, with owners and follow-up criteria.

A pilot duration or user count alone is not a readiness proof. The release decision is based on the task risk, observed defects, test evidence and the promises being made.

### Observe the first pilot

Ask each participant to try the published instructions on a clean supported
computer. Record the operating system, Docker and browser versions, and which
steps required help. Have them pair the browser, run the spending example, open
the source, and explain the result in their own words.

Have each participant choose a task they actually repeat. They can use their own
files locally with their permission. Ask them to set up the repeat, review
the next result in Today, and explain which files oouu can read. Observe a
missing-file recovery and have them reopen their work after an update or restore.

Record completion, elapsed time, help needed, misunderstandings, and defects
by scenario. Use synthetic data to reproduce defects for maintainers. The
release owner reviews the observations with the applicable acceptance gates and
records the release decision. [Acceptance matrix](../ACCEPTANCE_MATRIX.md)

## Sources

Accessed 2026-12-03. Release policy is a project proposal.

- O1: Docker Desktop resources and GPU modes: https://docs.docker.com/desktop/settings-and-maintenance/settings/ and https://docs.docker.com/desktop/features/gpu
- O2: SQLite backup API: https://www.sqlite.org/backup.html
