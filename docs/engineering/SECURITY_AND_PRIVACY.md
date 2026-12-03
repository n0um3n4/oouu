# Security, privacy and effect authorization

Status: proposed threat model and release requirements. A blueprint is not evidence that any sandbox or privacy guarantee is implemented. Last reviewed: 2026-12-03.

## 1. Security objective and limits

The framework executes local-model-assisted workflows on files the user has explicitly selected or made available through approved roots. Computation and inference remain local by default. Strict offline means no off-device application egress; authenticated local IPC, loopback and necessary private Compose communication remain permitted. Downloading a model, checking for updates and sending an email are separate network actions with explicit policy. Local-first does not mean that an email can be delivered without contacting an external mail system.

Protect against malicious file contents, hostile model outputs, accidental broad access, confused authorization, duplicate effects, compromised or malformed model artifacts, browser attacks against localhost, and failures during interrupted execution. The baseline also limits damage from a compromised data parser through isolation and narrow resource access.

Do not promise protection against a fully compromised operating system, a hostile administrator, a compromised container engine, hardware attacks or an attacker who already controls the user's unlocked account. Keep those boundaries clear in the product documentation. Encryption at rest and sandboxing reduce particular risks; they are not substitutes for an intact host.

The product is single-user and single-host initially. Multi-user remote hosting, LAN access, arbitrary plugins and untrusted generated-code execution require separate threat models and are deferred.

## 2. Trust boundaries

| Boundary | Trusted decision maker | Untrusted input | Required enforcement |
| --- | --- | --- | --- |
| Browser to local API | Core session and policy layer | Requests, origin, host, workflow definition | Authentication, origin/host checks, CSRF protection, schema and size validation |
| Model to tools | Core tool dispatcher | Tool name, arguments, generated plan | Capability, schema, budget and effect-policy checks |
| File broker to worker | Broker plus OS/container policy | Workbook/CSV/model-supplied selection | Scoped snapshots/handles, isolation, parser limits |
| Worker to core | Core result verifier | Results, paths, provenance claims | Output schema, size/hash checks, authoritative artifact publication |
| Core to mail connector | Effect controller | Draft content and requested recipients | Approval/policy binding, outbox state, recipient and attachment checks |
| Downloader to model registry | Verified artifact publisher | Remote metadata and bytes | Approved source, immutable revision, checksum, format and license review |
| Core to inference supervisor | Central pool plus authenticated supervisor | Requested catalog profile and bounded inference options | Fixed pinned executable; load/probe/lease/unload/cancel only; no arbitrary arguments or engine access |
| Host launcher to container engine | Trusted local launcher | User-selected approved roots/profile | Fixed templates, no arbitrary container specification |

No actor can grant itself a capability by including a field such as approved=true. Agent-to-agent messages do not transfer or amplify authority. Each child task receives an explicit subset of the parent's capabilities and budgets. The core recomputes effective authority at execution time. Per-agent model assignment changes neither authority nor data scope: pooled model instances isolate each request context, and model changes require qualified profiles. The core admits all model instances against a shared memory budget. Each compiled run fixes an ordered fallback-profile chain; every escalation records the selected attempt profile and rechecks resources. Outside-chain selection requires a revised plan, not an agent-created exception. MVP tasks form a static typed DAG with bounded agent subloops; dynamic graph expansion is deferred.

## 3. Docker is packaging and one isolation layer

The primary package is Docker Compose with Linux services and a localhost browser UI. A composed deployment is secure only when its actual permissions and networks meet the requirements below. Docker documents that control of the engine can permit broad host mounts and privileges. [S1]

### Mandatory container policy

- No Docker socket, remote engine API credentials or use_api_socket in the web, core, model or worker containers.
- No privileged containers, host PID namespace, unrestricted host network, broad home/root mounts or application-managed arbitrary device access.
- Non-root service users; rootless engine mode where supported and tested; drop capabilities; no-new-privileges; read-only root filesystem; bounded writable tmpfs and artifact volumes; process/CPU/memory limits.
- Pin image digests and platform. A mutable image tag is not a reproducible release.
- Pre-provision a bounded worker pool with fixed capabilities. Do not let a model or HTTP request supply an image, mount, entrypoint or container specification. A separate pre-provisioned Rust inference supervisor exposes only authenticated catalog-profile load/probe/lease/unload/cancel operations and launches pinned llama-server processes from trusted configuration.
- Put parser/calculation workers in a no-network environment. Exchange work through scoped local IPC or a validated artifact spool. Compose supports network_mode none; an omitted network instead joins a default network. [S2]
- Separate inference, management, downloader and connector networks. Deny by default and verify IPv4, IPv6, DNS and proxy behavior. A private service name is not by itself an egress policy.
- The required thin trusted host-side launcher applies approved fixed templates, checks prerequisites and pairs/opens the browser. A full native shell is optional. Its interface is local, authenticated, narrow and inaccessible to model/worker payloads. It is part of the trusted computing base and must be separately tested.

Do not silently fall back to an unsandboxed worker when a control fails. Disable the affected capability and explain the missing prerequisite. Default Docker seccomp, namespaces and read-only mounts are useful layers; the release evidence must state exactly which threats the configured worker boundary resists.

The container engine and application are distinct: strict offline blocks framework-controlled off-device traffic after dependencies are installed, while permitting authenticated local IPC and required private Compose communication. The app must also document external engine or OS update/telemetry behavior it cannot control rather than claim system-wide network silence.

## 4. Browser and localhost security

Bind the published application port to loopback explicitly. Inference, worker, metrics and administration ports are not published to the LAN. A localhost endpoint still needs authentication because browsers and other local processes can reach it.

Require a per-installation session secret and a secure first-run pairing flow. Validate Host and Origin against exact expected local values; reject DNS-rebinding names, wildcard CORS and cross-origin mutations. Use same-site HttpOnly cookies where appropriate, an explicit CSRF strategy, rate limits, bounded payloads and safe methods. WebSocket upgrades require the same checks. Do not put bearer secrets in URLs, downloadable diagnostics or model context.

Serve bundled UI assets. Render tool/model content with a restrictive Markdown/text renderer; disable raw HTML, remote images and executable links by default. Apply a restrictive CSP. Prevent untrusted workflow names, workbook cells, email subjects and error strings from becoming HTML, SQL, shell syntax or file paths.

The UI can view agents, tasks, evidence, draft outputs and model recommendations. It cannot issue generic OS commands. Automatic model selection is a constrained compatibility calculation. It does not let the model install another model, enable a connector or broaden a file root.

## 5. File discovery and artifact handling

Users explicitly grant a directory/root or choose individual files. Provide understandable read/write scope and an easy revoke action. Recursive search has bounds for depth, item count, time and file types. Exclude system directories, credential stores and hidden files unless a specific supported workflow requires explicit selection.

Do not authorize by string prefix or a one-time canonical-path comparison. Use descriptor-relative/brokered access and platform-specific protections against symlink, junction, hard-link and time-of-check/time-of-use races. If a safe file handle cannot be provided, copy an authorized snapshot into a private workspace while checking file identity and bounds, then operate on that snapshot. Revalidate external drives and mount identities after reconnect.

Workers receive only the current job's materialized inbox and output slot. They never receive the entire artifact store or a broad user-home mount. Use one job per slot. Revoke handles and clear job data after the process tree is reaped; quarantine a slot if termination or cleanup is uncertain. A new job must not observe an earlier job's inputs or outputs. Publication verifies expected artifact type, size and hash, then atomically makes a completed artifact visible. Preserve originals; overwriting a user file is a separate reviewed operation. Protect against path traversal in archive members and output names, and reject device files, sockets and other unexpected file types.

Keep source hashes, selected sheet/range, operation version, numeric policy and output hashes in provenance. Hashes support identity/integrity; they do not make untrusted content safe or prove correct analysis.

## 6. Spreadsheet attack and correctness policy

Reject unsupported encrypted documents, macro-enabled documents, external links, OLE/embedded executables and formula-driven external data access by default. Do not launch a desktop office application just to inspect an attachment.

Preflight OOXML archives before parsing: member count, absolute/relative paths, total decompressed size, per-member size, compression ratio, XML depth, total cells, styles and string limits. Apply a parse deadline and memory limit. openpyxl warns that its defaults do not protect against specific XML expansion attacks and recommends defusedxml. [S3] That is one defense; ZIP limits and worker isolation remain necessary.

Treat formulas and cached results as different data. Unsupported formulas cannot become verified calculation inputs simply because a cached value exists. Inspect hidden rows/sheets and merged-cell semantics according to a documented import policy. The final report must disclose excluded data and unresolved ambiguities.

For exports, distinguish approved formulas from untrusted text that starts with spreadsheet formula characters. Use an explicit export policy so CSV or workbook text cannot become an executable formula when opened elsewhere. Preserve raw source values and document escaped presentation values. Test carriage returns, tabs, leading whitespace and locale variants in this boundary.

No document content may modify the workflow, network policy, email recipients, model installation or access scope. Prompt-injection filters may detect suspicious content, but authorization is enforced independently in code. The same rule applies to a report from another agent.

## 7. Email authorization and outbox semantics

Draft creation is a local operation. Sending is an external effect. The product supports two authorization modes:

1. Review the exact proposed message for this send.
2. Apply a previously authorized policy with a narrow sender, recipients/domains, workflow, data scope, attachment rules, frequency, expiry and revocation control.

Both modes bind to a canonical proposal containing sender account, envelope recipients, To/Cc/Bcc, subject, body, attachment hashes/types/sizes and logical workflow/operation identity. Authorization belongs to the logical operation, not each transport attempt. A retry proved to have failed before submission may reuse unchanged authorization while its expiry, scope, revocation status and budget remain valid; this does not authorize automatically retrying an UNKNOWN outcome. If any relevant field changes, reevaluate policy or ask for new approval. Model-generated addresses must be checked against user-selected or otherwise explicitly authorized recipients. Do not accept hidden Bcc or header-injection characters.

Keep credentials in the connector boundary. The general model and data worker never receive them. Reserve an outbox operation durably before attempting a send. Store attempt number, stable operation identity, message hash, transport state and sanitized acknowledgement. A stable Message-ID is useful evidence but is not an SMTP deduplication guarantee.

MVP recipient policy is all-or-abort: require successful RCPT acceptance for every envelope recipient before sending DATA. If one recipient is rejected, abort the attempt without sending the body to the accepted subset. A changed recipient set is a changed logical operation requiring policy/approval evaluation. Remote SMTP requires authenticated transport over verified TLS, with hostname/certificate validation and no plaintext downgrade. Plaintext is permitted only for an explicitly local test sink.

Consumer milestone M3 includes drafts and a controlled local sink only. Actual external mail is enabled at M4 only after the UNKNOWN/reconciliation, recipient and transport gates pass.

### Required outcomes

| Observation | Product status and action |
| --- | --- |
| Draft exists, no authorization | Waiting for review/policy; no network send |
| Proven pre-submission failure or explicit refusal with known non-acceptance | Failed or retryable under the same unchanged logical operation while authorization remains valid and the bounded policy permits |
| Server accepts message with final successful acknowledgement | Accepted by mail server; delivery is not yet proven |
| Connection disappears after data submission and acceptance is uncertain | Unknown; do not automatically resend; reconcile or require an explicit user decision |
| A later bounce or provider failure arrives | Delivery failure update, preserving the original attempt record |

SMTP distinguishes message acceptance from later handling, and a lost final acknowledgement can lead to duplicate transmission. [S4] The release must never promise exactly-once email delivery. Where a provider supplies a documented idempotency mechanism, test that adapter's guarantee and its retention/scope; do not extrapolate it to generic SMTP.

Cancellation stops future dispatch. If a message was already accepted, report that fact; a local stop button cannot recall it. The review UI must prominently show uncertain outcomes and the consequences of retrying.

## 8. Model and dependency supply chain

Publicly downloadable does not automatically mean open source, commercially usable or redistributable. Track model license, original source, immutable revision, file hashes, quantization provenance, tokenizer/chat-template hashes, backend version and known restrictions. The model catalog includes only reviewed candidates; users see terms and size before an authorized download.

Prefer non-executable formats and disable remote custom code. Model files still reach native parsers and must be treated as untrusted binary inputs. Verify before publishing to the registry; load in the restricted inference process. A checksum proves equality to an expected artifact, not the trustworthiness of its author.

Disable automatic network fallback. Missing models produce an actionable local error or a download proposal. Backend or model upgrades require compatibility/evaluation gates. Signed update manifests, verified image digests and a rollback procedure protect the application distribution. Record dependency vulnerabilities with exploitability and remediation decisions rather than hiding warnings.

## 9. Secrets, telemetry, retention and deletion

Use an OS credential store through a narrowly scoped host bridge when available, or a documented encrypted local secret store unlocked by the user. Docker secrets or a mounted file transport a secret; they do not automatically provide encryption at rest. Do not mount an entire host keychain into a container. In a session-only mode, require re-entry rather than writing plaintext when secure persistence is unavailable.

No telemetry, analytics, hosted error reporting, CDN requests or remote model calls by default. Debug logging is local and metadata-first. Detailed content capture is opt-in per scope, has a retention limit and supports redaction before export. A support bundle must be previewable and exclude document contents, credentials, full paths, prompts and messages unless individually selected.

Store run history, model cache, documents, logs and credentials under distinct retention policies. Explain that external email copies, user exports, operating-system backups and SSD behavior can prevent a guarantee of irreversible deletion. Cryptographic deletion depends on key management and all relevant copies. Do not claim that deleting a database row wipes every physical trace.

## 10. Release evidence required

- Strict-offline workflow succeeds with off-device application egress blocked and dependencies already installed; authenticated local IPC/private service communication still works.
- Packet/network tests show no framework-owned off-device traffic in that mode, including off-device DNS/proxy routes; permitted internal service discovery is distinguished explicitly.
- Host/origin/CSRF/DNS-rebinding tests deny a hostile webpage access to mutation APIs.
- Worker cannot read an ungranted root, write the original, access credentials, create network connections or acquire Docker control.
- Root escape, archive expansion, formula injection and output-path attacks are covered by adversarial fixtures.
- Changed recipients/attachments invalidate approval; revoked/expired policies cannot authorize new sends. Proven pre-submission retries preserve the unchanged logical operation and check current validity; UNKNOWN does not automatically retry.
- Fault injection at every send boundary distinguishes accepted, failed and unknown; unknown never silently retries. Mixed RCPT acceptance aborts before DATA; invalid/missing TLS never downgrades remote sends.
- Model/backend/update artifacts are verified and rollback/recovery is demonstrated. Supervisor calls cannot choose arbitrary binaries/arguments; escalation cannot leave the compiled fallback chain; job-slot reuse cannot expose prior artifacts.
- Each advertised OS/architecture/container mode has its own sandbox and connector test evidence.

## Sources

Accessed 2026-12-03. Threat model and product controls are engineering proposals.

- S1: Docker Engine security: https://docs.docker.com/engine/security/
- S2: Compose container controls and network mode: https://docs.docker.com/reference/compose-file/container-spec/
- S3: openpyxl security guidance: https://openpyxl.readthedocs.io/en/stable/
- S4: SMTP semantics, RFC 5321, especially sections 4.2.5 and 4.5.3.2: https://datatracker.ietf.org/doc/html/rfc5321

## Optional future native-worker adapters

Native integration needs its own support matrix. Linux can use kernel-supported restrictions such as Landlock alongside other controls; query the actual ABI and test limitations rather than assume all kernels support the same rights. Windows AppContainer and macOS App Sandbox/XPC offer different isolation mechanisms. Neither a Job Object alone nor a spawned macOS child alone establishes the full intended file/network boundary. See official platform documentation before implementing an adapter:

- https://docs.kernel.org/userspace-api/landlock.html
- https://learn.microsoft.com/en-us/windows/win32/secauthz/appcontainer-isolation
- https://developer.apple.com/library/archive/documentation/Miscellaneous/Reference/EntitlementKeyReference/Chapters/EnablingAppSandbox.html
