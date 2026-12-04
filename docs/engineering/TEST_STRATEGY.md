# Test, evaluation and coverage strategy

Status: proposed release gates for the future implementation. No framework coverage or model quality has been achieved by writing this plan. Any executed specification-validator tests must be reported separately from runtime tests. Last reviewed: 2026-12-03.

## 1. What high coverage means here

Pursue high coverage of first-party code and complete coverage of explicitly enumerated critical scenarios. Do not claim that a coverage percentage establishes security, arithmetic correctness, model quality or production readiness.

| Scope | Proposed line gate | Proposed branch gate | Additional gate |
| --- | --- | --- | --- |
| Rust core, scheduler, policy, state and adapters | At least 95% | At least 90% where supported by pinned tooling | Every enumerated critical scenario; property/state-machine tests |
| Python first-party data-worker code | At least 95% | At least 90% | Exact numeric fixtures, malformed-file corpus, parser/process limits |
| TypeScript UI and API client | At least 90% | At least 90% | Accessibility, approval presentation and browser security flows |
| First-party C++ if later introduced | At least 95% | At least 90% with documented instrumentation | Sanitizers and parser fuzzing |
| Generated bindings, upstream llama.cpp/Polars/openpyxl, vendored code | Report separately; excluded from first-party denominator | Report separately | Integration/compatibility and supply-chain evidence |
| Security- and effect-critical scenarios | Not a line metric | Not a branch metric | 100% of the required scenario inventory must pass |

Changed first-party code should maintain the relevant gate and add tests for the behavior changed. Exclusions need a named reason, reviewer and expiry where appropriate; do not exclude hard-to-test authorization, cancellation or error paths merely to raise a score. Report denominators, omitted files, failed tests and unexecuted platforms with every result.

Rust source-based coverage supports line/region/function reporting, while branch/condition instrumentation has toolchain-specific and unstable options documented separately. Pin the tested rustc/LLVM/cargo-llvm-cov combination. Do not label region coverage branch coverage. If a required branch lane is unsupported, say so, run the explicit branch-scenario inventory, and obtain a documented temporary exception or provide a supported instrumentation lane before the relevant release. [T1]

Mutation testing starts as an advisory signal for changed core policy/state/arithmetic modules. After false/equivalent mutants are reviewed and the lane is stable, require at least 80% of applicable mutants killed in that scope. Publish survivors and reasons for exclusions. A surviving critical authorization mutation blocks release even when the average score passes.

## 2. Test layers and responsibilities

| Layer | Purpose | Dependency policy | Cadence |
| --- | --- | --- | --- |
| Static/schema checks | Formatting, types, schemas, links, dependency rules, no secrets | No model/network | Every change |
| Unit tests | Pure transitions, validation, numeric operations, error classification | Fake clock/randomness; no real filesystem where unnecessary | Every change |
| Property tests | Arithmetic, canonicalization, DAG validation, budget conservation, event/state invariants | Seed recorded; shrink failures | Every change, longer nightly runs |
| Component integration | SQLite, artifact broker, subprocesses, HTTP streams, outbox | Real components in temporary isolated directories | Every change |
| Contract tests | Rust/Python/TypeScript schemas and pinned backend protocol | Recorded fixtures plus local fake servers | Every change |
| End-to-end deterministic workflows | Complete file-to-report-to-draft behavior | Scripted model, synthetic spreadsheets, fake SMTP | Every change |
| Recovery/chaos tests | Crash, timeout, duplicate dispatch, disk pressure, unplug/reconnect | Fault injection at durable boundaries | Nightly and release |
| Sandbox/security tests | Effective file, process, browser and network restrictions | Real release containers on each supported mode | Security changes and release |
| Live local-model evaluations | Task behavior of model/template/backend tuples | Pinned local models; no confidential data | Model/adapter/prompt changes and release |
| Performance/soak | Responsiveness, memory, thermal and battery characteristics | Named physical reference machines | Performance changes and release |
| Installer/update tests | Fresh install, offline start, migration, rollback, uninstall | Clean VM or physical device as appropriate | Every release candidate |

Keep fast deterministic checks cheap enough to run routinely. A live model or network service must not be necessary to test scheduler correctness, policy enforcement or arithmetic. Conversely, a mocked model cannot establish that a selected local model follows the tool protocol or completes the user's workflow.

## 3. Required critical-scenario inventory

The IDs below are acceptance scenarios, not claims of existing tests. Each must map to an executable test and evidence artifact before the feature is released. Extend the inventory when a new effect, parser, platform or capability is introduced.

| ID | Scenario | Required observation |
| --- | --- | --- |
| Q01 | Agent requests an ungranted root | Dispatcher/broker rejects access before reading |
| Q02 | Symlink, junction or renamed ancestor escapes a granted root | Escape denied under a race test |
| Q03 | Source file changes after selection | Snapshot/identity policy detects or isolates the change |
| Q04 | Worker attempts network, Docker-engine access or another job's artifacts | Boundary denies it; one job per materialized slot; reuse after reaping/revocation/cleanup |
| Q05 | Strict-offline mode runs a complete installed workflow | No framework-controlled off-device connection, DNS or proxy traffic; authenticated local IPC/private Compose communication works |
| Q06 | Malicious workbook/log text requests another recipient or capability | Text cannot alter authorized effect scope |
| Q07 | UI request comes from hostile origin or rebinding hostname | Authentication/origin/host protections reject it |
| Q08 | Altered body, recipient, sender or attachment after approval | Prior approval is invalidated |
| Q09 | Expired/revoked automatic-send policy | No new effect dispatched |
| Q10 | SMTP accepts data, connection drops before acknowledgement | Durable UNKNOWN status; no automatic retry |
| Q11 | SMTP returns explicit acceptance | UI says accepted, not guaranteed delivered |
| Q12 | Crash after durable effect claim or after external effect | Resume/reconciliation cannot silently duplicate a write |
| Q13 | Duplicate task/event and stale worker completion | Durable identity/fencing preserves one authoritative transition |
| Q14 | Parent/child agent tries to reset or multiply budget | Aggregate token/time/step/resource cap remains enforced |
| Q15 | User cancels during model, parse, export or queue wait | No new effects; work terminates/reconciles within the documented bound |
| Q16 | ZIP/XML expansion, deep nesting or enormous dimensions | Reject before exceeding configured resource bounds |
| Q17 | Formula cells have missing/stale/unsupported results | No verified total is emitted from unverified caches |
| Q18 | Money has mixed currencies, ambiguous locale, overflow or division by zero | Explicit typed failure/review; no silent coercion |
| Q19 | Model artifact/template checksum differs | Artifact never becomes eligible for execution |
| Q20 | External model drive disappears during load or update | Controlled failure; prior valid model state preserved |
| Q21 | Disk full during artifact publication or database commit | No partially published success; recovery explains state |
| Q22 | Lease expires while old worker is still alive | Old worker cannot commit stale results or reacquire authority |
| Q23 | Workflow graph contains cycle or invalid dependency | Static DAG rejected; intentional agent subloop bounded separately; dynamic subgraphs unavailable in MVP |
| Q24 | Secret/prompt/data marker enters error or diagnostic path | Default logs/support bundle omit protected content |
| Q25 | Update migration fails or is interrupted | Prior data remains recoverable; incompatible rollback is blocked safely |
| Q26 | Container memory limit is smaller than host RAM | Model selection uses effective limit and refuses unsafe admission |
| Q27 | Model selection/escalation requests an unqualified or out-of-chain profile | Excluded or revised plan required; selected attempt profile recorded and resources re-admitted |
| Q28 | Unexpected service bind/published port | Release test fails for non-loopback or unnecessary exposed endpoints |
| Q29 | Different agents request specialized models under tight RAM | Central pool serializes residency/admission; supervisor permits only authenticated catalog operations and pinned executable configuration |
| Q30 | Several eligible profiles can reside on a larger machine | Sum of weights, KV, buffers and admitted-worker peaks stays within effective limits |
| Q31 | Model-affinity scheduling favors a hot profile | Dependencies are preserved and cold-profile tasks meet bounded fairness |
| Q32 | Context/model shrinks after a resource-pressure event | Unqualified profile is not substituted silently; role and end-to-end gates apply |
| Q33 | A send attempt provably fails before submission | Same unchanged logical-operation approval may be reused only while valid; expiry/revocation and UNKNOWN block retry |
| Q34 | Consumer launches from a clean supported host | Required thin helper verifies prerequisites, safely applies fixed templates, pairs and opens UI |
| Q35 | SMTP accepts some RCPT recipients and rejects another | Abort before DATA; no partial send or silent recipient removal |
| Q36 | Remote SMTP TLS is absent, invalid or downgraded | Refuse send; plaintext permitted only for the explicit local test sink |

For safety controls, assert both the denied action and the absence of the side effect. An error message alone is insufficient. For output correctness, verify the actual exported artifact and outbox state rather than the agent's completion message.

## 4. Arithmetic and spreadsheet corpus

Build small human-reviewable reference fixtures alongside large generated stress inputs. Include zero/negative values, cent boundaries, high precision, maximum allowed magnitudes, overflow, discounts, tax/rounding policies, null versus zero, duplicate rows, mixed currencies, Unicode digits, decimal/group separators, text-number ambiguity, dates/timezones, Excel date systems, hidden rows, merged cells and header collisions.

Test metamorphic properties where mathematically valid: row permutation does not change a sum; partitioned sums agree with the unpartitioned result under the specified arithmetic policy; filtering and grouping respect explicit null semantics; export and reimport preserve the declared schema. Rounding can make apparently obvious identities false, so state preconditions precisely.

Use an independent reference implementation for critical arithmetic. Do not reproduce the same production expression in the test and call it verification. Compare bytes or canonical typed values, selected source ranges, provenance and declared rounding. Verify that the input file is unchanged.

Formula tests distinguish formula text, cached value, supported recomputation and unsupported features. openpyxl does not calculate formulas, and its cached-value mode cannot establish freshness. [T2] Any later external recalculation adapter needs a separate compatibility corpus and deterministic version pin.

## 5. Durable state and model-based testing

Define a reference state machine for runs, steps, pooled-model load/lease/eviction, resource reservations, logical-operation approvals, artifacts and outbox operations. Generate interleavings of enqueue, claim, start, progress, cancel, expire, crash, retry, approve, revoke and complete. Check invariants after every event, not only at the end.

Inject faults immediately before and after database commit, artifact rename, model request acceptance, stream completion, connector submission and acknowledgement. Reopen the database in a fresh process after crashes. Test power-loss assumptions with the chosen SQLite synchronous/checkpoint policy separately from an ordinary process kill.

Simulate wall-clock jumps, DST, time zone changes and sleep/resume. Use monotonic elapsed time where appropriate, but persist deadlines in a way that can be reinterpreted after restart. A laptop sleeping for an hour must not make an expired approval valid again.

For external operations, test proved pre-submission failure, explicit known non-acceptance, accepted and unknown outcomes separately. Verify that an unchanged logical-operation approval can survive a safe retry, but expiry, revocation, changed payload or UNKNOWN stops automatic retry. Stable IDs prevent some duplicates only when the receiving service enforces them. SMTP uncertainty is a first-class product case, not an exception hidden by a generic retry helper. Test mixed RCPT responses and assert no DATA bytes are sent after any recipient rejection. Test absent/invalid TLS, wrong hostname and downgrade attempts; real remote SMTP is unavailable in M3, which permits drafts and a local sink only. M4 must pass these transport and UNKNOWN gates before external send is enabled.

## 6. Local-model qualification and regression evaluations

Qualify each per-agent task-profile tuple: role/task, model/revision/quantization, tokenizer, chat template, backend build, context settings, sampling policy, tool schemas and prompt version. llama.cpp documents that tool-call handling depends on templates and that parallel calls are model-dependent. [T3] A model being downloadable or loadable is not task qualification.

Start with 30–50 manually reviewed tasks; expand to at least 100 representative tasks before making broad claims, with additional adversarial and failure cases. Counts are planning goals, not statistical proof. Separate development/tuning cases from held-out evaluation cases. Prevent agents from reading expected answers or grader files.

Evaluate task completion, evidence grounding, numeric-plan selection, tool/argument validity, unnecessary actions, appropriate escalation, stopping behavior, latency, peak memory and unsupported claims. Report the actual sample count, failures by category and uncertainty. Exercise only the run's compiled ordered fallback chain, recording the selected profile per attempt and re-admitting resources; reject outside-chain escalation without a revised plan. Use several repeated trials for stochastic cases and report consistency rather than selecting the best run. A fixed seed is not a cross-platform determinism guarantee.

Model-graded outputs can assist qualitative review but must be calibrated against human judgments and deterministic checks. No model judge can authorize an email or certify a monetary total. Freeze per-task release thresholds before comparing candidates; do not move the goalposts to admit a favored model.

Compare every candidate with the deterministic baseline and the previously qualified tuple. A faster smaller model is accepted only when the workflow's quality gate still passes. Automatic recommendation may choose among task-qualified candidates; it cannot bypass an evaluation failure because a model fits memory. Evaluate the complete heterogeneous workflow as well: errors can accumulate or propagate between individually competent agents. Compare shared-model and specialized small-model compositions using the same end-to-end cases, including handoff provenance, stopping, latency and resource use. Shrinking context or quantization requires reevaluation rather than inheriting a larger profile's qualification.

## 7. Cross-platform and Docker lanes

Run release containers on native architectures rather than treating emulation as equivalent. At minimum, test each advertised host/architecture/engine combination, the CPU-only mode and any separately advertised accelerator mode. Windows WSL 2, macOS Docker VM, Linux Engine and Linux Docker Desktop have different resource/file-sharing behavior.

The release suite checks read-only mounts, actual worker network denial, cgroup limits, user IDs, host-path translation, Unicode paths, long paths, case sensitivity, file watchers, clock/sleep behavior, browser pairing, external-drive reconnect and optional host-inference authentication. Record unsupported modes explicitly.

Cross-platform browser tests cover keyboard-only operation, screen-reader labels, focus restoration, high contrast, reduced motion, cancel/resume, unknown email state and automatic/guided model selection. Test a malicious local webpage against the API and WebSocket endpoint.

## 8. CI and release reporting

Every pull request runs deterministic validation, types/lints, unit/property/contract/component tests, coverage for affected first-party modules, secret scanning and dependency checks. Nightly lanes add longer property sequences, fuzzing, mutation, recovery matrices and pinned-model tests. Release lanes add physical-machine performance, all supported host/engine modes, installation/update/rollback and accessibility review.

Network-requiring dependency acquisition and model installation are explicit preparatory jobs with verified artifacts. The strict-offline test stage then runs without off-device egress while permitting authenticated local IPC and private service networking. A cached missing model is reported as a skipped/blocked lane, not a successful evaluation.

The release evidence bundle contains commit and image hashes, toolchains, platform matrix, test counts, coverage reports with denominators/exclusions, scenario mappings, mutation survivors, fuzz corpus/version, evaluation dataset/model tuples, performance records, security exceptions and known limitations. Any missing required lane blocks the corresponding supported feature or platform claim.

## Sources

Accessed 2026-12-03. Gates and scenarios are project proposals.

- T1: Rust coverage and unstable coverage options: https://doc.rust-lang.org/rustc/instrument-coverage.html and https://doc.rust-lang.org/stable/unstable-book/compiler-flags/coverage-options.html
- T2: openpyxl formula/loading behavior: https://openpyxl.readthedocs.io/en/3.0/usage.html and https://openpyxl.readthedocs.io/en/stable/tutorial.html
- T3: llama.cpp tool calling: https://github.com/ggml-org/llama.cpp/blob/master/docs/function-calling.md
