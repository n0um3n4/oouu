# Product requirements

## 1. Product and users

The product is a local-first task application with reusable agent workflows. A nontechnical user should be able to choose a task, select approved inputs, review a plan, run it, understand the result, and control external actions. Advanced users can connect agents and tools in a visual graph without losing the same permissions, budgets, and auditability.

Primary personas:

- **Everyday operator:** runs recurring spreadsheet/report/email tasks; needs understandable results and easy recovery.
- **Power user:** builds templates by connecting roles and tools; needs schemas, version history, and preview runs.
- **Local administrator:** chooses approved model catalogs, storage locations, connectors, and limits.
- **Extension developer:** supplies typed tools or model adapters; must pass conformance and security qualification.

General-public accessibility is a product requirement. Docker is the proposed packaging route, not a claim that every consumer already has Docker or can operate a terminal. Guided installation/preflight and a local web interface are required before a consumer release.

Version 1.0 serves English-speaking users. The app, bundled workflow examples,
user guide, and role and workflow qualification use English.

## 2. Scope and boundaries

| Stage | Included | Deferred |
| --- | --- | --- |
| Developer preview | Rust service contracts, CPU local inference, synthetic CSV workflow, SQLite recovery, CLI and basic UI. | Public model marketplace, arbitrary code execution, hosted inference. |
| Consumer MVP (M3) | Guided Docker setup, automatic model recommendation, file import, CSV and bounded XLSX support, calculations, verified report, email drafts/review and local test-sink submission, reusable workflows. | Real off-device email remains disabled until M4 connector gates; full Excel compatibility, arbitrary spreadsheet macros, unrestricted agents. |
| Verified v1 | Supported OS/architecture matrix, signed distribution, robust updates/backups, accessibility, permission policies, sustained pilot, published qualification results. | Multi-machine agent cluster, team tenancy, mobile, fine-tuning. |
| Later | More file types, optional formula engine, advanced GPU adapters, remote connectors, richer workflow authoring. | Features are added through RFCs and measured demand. |

The framework manages local agents, not model training. A model can propose a calculation plan, but deterministic code performs the calculation. A model can draft an email, but trusted code validates authorization and submits a frozen message. Agent collaboration is structured exchange, not unrestricted conversations that can create new permissions.

## 3. Core requirements

### PR-01 — Local data boundary

Inference, embeddings, indexing, calculations, and workflow records remain on the selected device in the default mode. No remote model fallback exists. Strict-offline mode permits only enumerated authenticated local IPC, loopback, and private Compose service traffic; it forbids off-device application egress after required assets are installed, including DNS, telemetry, downloads, and redirects to external destinations. Optional model downloads, update checks, and external email each have their own visible network policy. Docker Desktop or operating-system telemetry is outside the application process and must be disclosed and considered in deployment qualification rather than silently covered by an application-only promise.

### PR-02 — Guided hardware and model setup

Detect OS, architecture, available RAM, container/VM limits, available storage, CPU features, and optional accelerator support. Expose what was detected and what could not be measured. Do not guess usable host memory from a container's view alone. Model recommendation considers task capabilities and language quality in addition to fit. Display download size, additional temporary space, expected resource class, license information, recommendation reason, and estimate-versus-measurement labels. Users can override a recommendation subject to hard resource and compatibility constraints.

### PR-03 — Files and discovery

The user imports selected files through the browser, or grants a specifically configured source directory through the launcher. A browser file picker imports bytes; it does not confer host filesystem access on Docker. Discovery stays within granted roots, returns candidates with dates and names, and asks for a choice when multiple versions are plausible. Default processing uses immutable imported snapshots; original files remain unchanged. Exclusions cover secrets, browser profiles, system folders, hidden paths unless selected, and uncontrolled symlink traversal.

### PR-04 — Calculations and spreadsheet fidelity

Support a documented subset: selection, filtering, grouping, counts, sums, joins with declared cardinality, ratios with zero-denominator policy, and simple projections. Require column mapping, explicit types, locale, currency, units, date/time zone rules, missing-value policy, duplicate policy, and formula handling. Never silently evaluate Excel formulas through an XLSX reader or treat cached formula values as fresh. Unsupported features produce an actionable explanation. Financial amounts use exact typed representations with explicit rounding; mixed currencies require separate totals or an authorized conversion source and date.

### PR-05 — Agent workflows

Offer prebuilt task templates first. Each workflow is a versioned static typed graph with validated dependencies, bounded agent loops, time and resource budgets, cancellation, and review steps. Agents have named roles, permitted tools, input/output schemas, concise context, and task-qualified model profiles. Different agents may use different small models, while the runtime controls residency and reuses identical models when beneficial. Smaller subtasks must still pass individual and end-to-end quality tests. Constrained machines load specialists serially; multiple models remain resident only when the total measured budget permits. A deterministic task can run without a model if mappings and operations are known and the deployment itself is supported. Dynamic graph generation is a later extension.

### PR-06 — Email

The normal first-run experience produces a preview with recipients, subject, body, and attachments. Approval binds the frozen message and SMTP envelope. Users may create a narrowly scoped saved sending policy for recurring tasks, with clear recipient, source, attachment, frequency, and content rules; authorization is checked at execution time. A model cannot approve itself. The UI distinguishes draft, waiting for approval, submitting, accepted by server, failed, and outcome unknown. It never equates SMTP acceptance with inbox delivery.

### PR-07 — Recovery and history

Persist workflow versions, model manifests, tool versions, inputs, outputs, approvals, step attempts, and external-effect state. Recover after process failure, laptop sleep, removable-disk loss, interrupted downloads, and supported application updates. Replay recorded observations; do not regenerate a previously committed model decision and call that deterministic replay. User-visible history supports retrying safe stages, exporting results, and deleting selected data according to documented retention limits.

### PR-08 — Simple UI

The main journey is: choose task → choose inputs → confirm interpretation → run → review result → approve any external action. Show understandable statuses and progress; provide cancel and retry where meaningful. Put model names, token statistics, raw traces, and advanced workflow internals behind optional details. The graph editor offers typed ports, clear validation, keyboard alternatives, and a plain-language outline of what each connection does. A basic template must work without editing a graph.

### PR-09 — Honest capability communication

Unsupported hardware, inadequate RAM, incompatible tool-calling templates, formula features, missing credentials, and network-policy conflicts must produce actionable errors. Estimates are labeled. An agent report distinguishes observations, calculations, and hypotheses. Product copy never promises arbitrary autonomous tasks, universal spreadsheet fidelity, guaranteed email delivery, or a model that is universally best.

### PR-10 — Quality and release accountability

Version every release-affecting dependency. Use deterministic tests for invariant behavior, model evals for model behavior, real-hardware tests for resource claims, and human usability tests for the consumer journey. Publish achieved coverage by component, with exclusions and limitations. A high line percentage is not a substitute for authorization, crash recovery, numeric correctness, or supported-platform verification.

## 4. First end-to-end acceptance scenario

A user imports three synthetic sales files, chooses the sales-summary template, confirms the date and currency interpretation, and receives an exact per-currency total plus a report with source references. An analyst role maps the columns, a deterministic worker computes totals, a verifier checks invariants, and a writer role drafts the message. The user previews recipients and attachments, then approves a frozen message. A controlled mail sink accepts it. Killing the process before/after selected steps does not lose completed work; ambiguity at submission is reported rather than automatically resent.

This scenario must pass in strict-offline draft mode and in explicitly enabled connector mode. Model installation happens separately and can be preseeded for disconnected environments. The simulated mail sink test must never depend on real recipient inboxes.

## 5. Nonfunctional priorities

Prioritize correctness, explicit data boundaries, responsiveness, recoverability, and approachable UX before adding many models or agents. Eight-GB machines are a conditional constrained tier; 16 GB is the primary proposed target, and 32 GB enables qualified enhancements. These are product decisions informed by the hardware study, not measured universal requirements. Resource admission uses available memory and a measured process budget, not installed RAM alone.

The first supported platform may be staged, but a release must name the exact OS/architecture/deployment modes it has verified. A Linux developer preview must not be advertised as a finished Windows/macOS consumer application.
