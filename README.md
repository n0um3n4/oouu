# Local Agent Workflows — engineering blueprint

Revision 0.1 includes a runnable developer preview and the roadmap for a consumer release.

Build a local-first application that downloads suitable public model weights, runs inference on the user's machine, and coordinates specialized agents and deterministic tools through reliable workflows. The first useful task is: find selected spreadsheets, calculate a verifiable report, prepare an email, and send only within the user's approved scope.

The preview includes CLI and loopback browser workflows, isolated spreadsheet summaries, verified run history, and local state recovery. Use the roadmap for planned product capabilities and the validation report for measured preview results. [Roadmap](docs/ROADMAP.md) · [Validation report](quality/VALIDATION_REPORT.md)

## Start here

1. [Product requirements](docs/PRODUCT_REQUIREMENTS.md): what the application must do and what is deliberately deferred.
2. [Hardware and audience](docs/HARDWARE_AND_AUDIENCE.md): evidence, uncertainties, and 8/16/32 GB design tiers.
3. [Deployment and UX](docs/DEPLOYMENT_AND_UX.md): Docker Compose, a simple local browser UI, guided model choice, and platform caveats.
4. [Architecture](docs/ARCHITECTURE.md), [protocols](docs/PROTOCOLS.md), and [model strategy](docs/MODEL_STRATEGY.md).
5. [Roadmap](docs/ROADMAP.md), [90-story backlog](docs/BACKLOG.md), and [acceptance matrix](docs/ACCEPTANCE_MATRIX.md).
6. [RFC index](docs/rfcs/README.md) and [ADR index](docs/adrs/README.md).
7. [Language guidelines](docs/engineering/LANGUAGE_GUIDELINES.md), [performance](docs/engineering/PERFORMANCE.md), [tests](docs/engineering/TEST_STRATEGY.md), [security](docs/engineering/SECURITY_AND_PRIVACY.md), and [release operations](docs/engineering/RELEASE_OPERATIONS.md).
8. [Developer workflow](docs/DEVELOPER_WORKFLOW.md) and [validation report](quality/VALIDATION_REPORT.md).

## Main design decisions

| Concern | Proposed decision |
| --- | --- |
| Distribution | Docker Compose with a localhost browser UI; guided platform launchers for consumers. |
| Runtime | Rust control plane, explicit durable state machine, SQLite on a local durable volume. |
| Inference | Versioned llama.cpp adapter; CPU container baseline; qualified optional host acceleration. |
| Agents | Roles with separate instructions, tools, and model profiles; a memory-aware pool shares or swaps qualified models. |
| Data tools | Isolated Python workers; declarative validated calculations; exact numeric policies. |
| Interface | TypeScript, simple task templates first, accessible visual workflow editing second. |
| Models | Automatic recommendation from curated manifests, hardware measurements, task qualification, and license eligibility. |
| Data movement | Local inference by default; separately authorized model downloads and email egress. |
| Safety | Read-only source imports, bounded workers, approval-bound outbox, fail-closed authorization. |
| Quality | Conventional tests, fault injection, model evaluations, performance qualification, and usability studies. |

Docker makes distribution reproducible; it does not eliminate hardware, security, licensing, or usability work. A containerized Linux inference process on a Mac must not be assumed to have host Metal access. An ordinary browser cannot mount arbitrary host folders into a container. Both issues have explicit designs and release gates in this package.

## Try the specification checks

Use Python 3.12+, GNU Make, and the pinned development requirements. The small semantic harness itself is dependency-free; its full test suite also checks JSON Schemas, and coverage uses the pinned measurement tool.

```bash
make help
make bootstrap
make test
make demo
make check
make coverage
make package
```

`make demo` processes only included synthetic CSV data and writes a local result. It does not run a model or send email. `make check` validates this blueprint. Future-runtime targets fail with an explicit message until their implementation exists; they never report an absent component as passing.

On Windows, these contributor commands can run in WSL2. End users are not expected to install Python, Rust, Node, or Make: the proposed product launcher and images supply their runtime. Actual consumer installers and images remain backlog work.

## Rust workflow compiler

Run `make rust-check` for formatting, Clippy, and tests on the pinned toolchain. The `oouu-core` crate compiles typed in-memory plans and returns their dependency order. The fixture loader accepts version 1 JSON, caps input at 64 KiB, and preserves node metadata alongside the compiled plan. Run `make rust-demo` to execute the bundled offline sales fixture with the trusted Python tools and print its verified report and unsent draft. The fixture driver journals recorded runs and tool attempts. Production scheduling and runtime authorization remain future work.

To save the preview and journal the run, pass an existing local artifact directory as the second argument. The directory contains the SQLite journal of runs and tool attempts plus the completed preview blobs.

```bash
cargo run --quiet --locked -p oouu-core --bin sales_fixture -- "$(command -v python3)" /path/to/artifacts
```

Set `preview_sha256` to the reported hash without the `.blob` suffix to reopen a stored preview. Replay checks the stored bytes and does not start Python.

```bash
cargo run --quiet --locked -p oouu-core --bin sales_fixture -- replay /path/to/artifacts "$preview_sha256"
```

Use `sales_fixture recover /path/to/artifacts` to retire abandoned worker leases and mark their runs as interrupted. Recovery requires exclusive journal access. Stop older demo binaries before recovering a journal created before this command was added. A recorded run whose lease expires also appears as interrupted.

Use `sales_fixture history /path/to/artifacts` to list the 50 most recent runs. Use `sales_fixture replay-run /path/to/artifacts 1` to replay the verified preview for a successful run by ID.

Use `sales_fixture cancel /path/to/artifacts 1` to request cancellation of a recorded run. History shows `cancelling` after the request commits and `cancelled` when the driver stops or recovery finalizes the run.

Run `cargo run --quiet --locked -p oouu-core --bin hardware_probe` for local Linux memory observations. The output labels unknown cgroup data and reports only the process-visible hierarchy.

Run `cargo run --quiet --locked -p oouu-core --bin model_candidate` to print the default 0.5B evaluation candidate. Select the 1.5B candidate with `--candidate qwen2.5-1.5b-q4-k-m` after Cargo's `--`. Pass `--verify` to check the selected candidate's GGUF bytes from standard input.

```sh
cargo run --quiet --locked -p oouu-core --bin model_candidate -- --candidate qwen2.5-1.5b-q4-k-m
cargo run --quiet --locked -p oouu-core --bin model_candidate -- --candidate qwen2.5-1.5b-q4-k-m --verify < /path/to/reference.gguf
```

A recorded [Linux CPU smoke result](quality/linux-cpu-smoke.json) covers one synthetic completion. Reproduce it with `python3 scripts/smoke_local_model.py BACKEND_ARCHIVE MODEL_GGUF` using the pinned [llama.cpp release](https://github.com/ggml-org/llama.cpp/releases/tag/b12972) and [catalog artifact](models/catalog/qwen2.5-0.5b-q4-k-m.json). This is feasibility evidence. Model qualification requires the task corpus, measured resource limits, and isolation checks.

The CPU evaluation stages verified copies of the backend archive and model in a private temporary workspace before loading them. Set `TMPDIR` to a local directory with room for the model, archive, and unpacked backend if the default temporary filesystem is too small. Each completion runs in a private network namespace with only loopback and allows up to 64 KiB of stdout and 256 KiB of diagnostics within its 40-second deadline. Linux stops an active completion if its evaluator dies.

On the next evaluation using the same temporary location, the evaluator recovers abandoned workspaces in its private `oouu-cpu-staging-v1-<uid>` directory before staging new copies. The evaluator and its completions hold a lease while they use a workspace.

Run `make cpu-isolation-check` to exercise network isolation, evaluator termination, and workspace recovery with synthetic data. CPU evaluation uses `unshare` and `setpriv` from util-linux. The check also uses Linux process file descriptors to observe the completion's exit.

The [offline smoke evidence](quality/linux-offline-smoke.json) repeats the CPU completion and the deterministic sales demo independently in a fresh Linux network namespace. To repeat the deterministic sales demo in an isolated namespace, run `unshare --map-current-user --net target/debug/sales_fixture` with the Python interpreter path as its argument.

Run `python3 -m scripts.evaluate_sales_mapping BACKEND_ARCHIVE MODEL_GGUF` for the [synthetic column-mapping corpus](examples/evals/sales-column-mapping.v1.json). The evaluator checks both corpus splits before loading a model and counts replies with duplicate keys or unsupported column values as invalid output. The [recorded evaluation](quality/linux-sales-mapping-eval.json) reports development and held-out outcomes separately.

Measure the same candidate offline on Linux x86-64 with the pinned files and user namespaces enabled.

```sh
OOUU_BACKEND_ARCHIVE=/path/to/backend.tar.gz OOUU_MODEL_GGUF=/path/to/model.gguf \
  make model-candidate-benchmark
```

The [recorded benchmark](quality/linux-model-candidate-benchmark.json) reports timing, per-process peak memory and quality separately. The model remains an evaluation candidate.

Run `make model-evidence-check < benchmark.json` on a saved benchmark report. The audit checks the pinned identities and recomputes grades and header reviews from the recorded answers. The bundled 1.5B benchmark shows a guess on the ambiguous-currency case, where the reviewed answer was an abstention.

```sh
python3 -m scripts.audit_sales_mapping < quality/linux-model-reference-benchmark.json
```

Older records are marked `incomplete` when they lack pins such as the prompt and grammar digest. The Python command exits with 0 for consistent evidence, 1 for incomplete evidence, and 2 for invalid or contradictory reports.

Set `OOUU_MODEL_HELD_OUT_PASSES=3` on the benchmark command to run the full corpus once and its held-out cases twice more. The report records each held-out pass and identifies cases whose graded outcome or observed column changed. It also records the SHA-256 of the ordered case IDs, prompts, and grammars.

Set `OOUU_MODEL_EVAL_LANGUAGE=es` to use localized prompts and normalized Spanish headers. Use `--language es` with the standalone evaluator. Reports identify the language and corpus digest. English is the default. [Spanish corpus](examples/evals/sales-column-mapping.es.v1.json)

Audit the four recorded Linux runs with this command. To collect a new matrix, save a benchmark with three held-out passes for each candidate and language and pass the four file paths in any order.

```sh
python3 -m scripts.audit_sales_mapping --matrix quality/model-eval/*.json
```

The matrix lists missing pairs, pairs with too few held-out passes, and each report's grades and abstention cases. It uses the same exit codes as the single-report audit and leaves model qualification as a separate release decision.

The benchmark includes `header_review` results for the order ID, currency, and sale amount. It reports supported and unsupported case counts and compares raw and checked proposals within the supported cases. [Recorded results](quality/VALIDATION_REPORT.md)

Set `OOUU_MODEL_CANDIDATE=qwen2.5-1.5b-q4-k-m` and supply the pinned larger model file to measure it on the same corpus and CPU settings. [1.5B candidate manifest](models/catalog/qwen2.5-1.5b-q4-k-m.json) · [Recorded reference benchmark](quality/linux-model-reference-benchmark.json)

Build the Rust driver with `cargo build --locked -p oouu-core --bin sales_fixture`, then run `python3 -m scripts.assist_sales_mapping BACKEND_ARCHIVE MODEL_GGUF` for the guided local fixture. The fixture shows the candidate's proposal when it agrees with the uniquely supported header. The operator explicitly confirms `amount` before the Rust demo calculates a report and unsent draft.

Run `make fixture-worker-check` as a non-root user on a Linux Docker host. It checks the reviewed preview, exact CSV and XLSX summaries, rejection of cached formulas, and memory-limit enforcement in a disposable 32 MiB container. It also checks journal replay and the Rust XLSX result through a read-only worker socket mount. The fixture driver uses `sales_fixture isolated <socket-path> [artifact-directory]` with a worker provisioned by a trusted launcher.

Use `sales_fixture summarize-csv isolated <socket-path>` or `sales_fixture summarize-xlsx isolated <socket-path>` with selected bytes on standard input and a pre-provisioned worker. The preview accepts up to 1 MiB and 1,000 data rows. CSV uses UTF-8 and comma delimiters. Each file needs exactly one recognized heading for order ID, currency, and sale amount. The columns may appear in any order. When the CSV differs from the canonical `order_id,currency,amount` order and spelling, the summary names the original headings in `source_columns`. [Supported headings](tools/sales-header-evidence-v1.json)

XLSX requires one visible `Sales` sheet with the canonical columns and supported values. Rust validates the worker frame, source digest, coordinates, and exact MXN result format. For live CSVs it also checks the headings and independently recomputes the total from the selected rows. A Python interpreter path is available for synthetic tests.

On a non-root Linux account with a local Docker engine, run the complete import preview with a bundled CSV.

```sh
OOUU_SALES_FORMAT=csv OOUU_SALES_INPUT=examples/sales-mapped.fixture.csv make sales-import
```

The demo maps `folio_pedido`, `codigo_moneda`, and `importe_venta` and totals MXN 0.09. Set `OOUU_SALES_INPUT` to one selected local file and `OOUU_SALES_FORMAT` to `csv` or `xlsx`. The launcher captures a stable byte snapshot and checks for 128 MiB of available memory above existing preview reservations on the Docker engine. It supplies the snapshot through a private socket and prints the verified JSON after worker cleanup. The original file stays outside the container. The command keeps the snapshot in memory and makes summary retention an explicit choice by the caller.

Run `make compose-preview-check` on a local Linux Docker host with Compose to build the two pinned images and run the fixture with networking disabled in both containers. The check removes its temporary project and replays the saved preview from a fresh core container. See the [Linux Compose preview result](quality/linux-compose-preview-smoke.json).

## Everyday workflow demos

Run all bundled everyday examples with `make demos`. To list the available examples or run one by ID, use these commands.

```sh
cargo run --quiet --locked -p oouu-core --bin workflow_demo -- --list
cargo run --quiet --locked -p oouu-core --bin workflow_demo -- repair-quotes
```

Each example runs the same typed read, verify, and present workflow with deterministic code and bundled synthetic inputs. The JSON reports record the workflow digest and a digest for every input.

| Demo ID | What to look for |
| --- | --- |
| `repair-quotes` | Differences in repair scope, unlisted disposal, and an inconsistent total |
| `monthly-spending` | Exact totals by month and currency, refunds, and overlapping or conflicting statement rows |
| `family-week` | A merged agenda with conflicting events and times that need confirmation |
| `returns-and-warranties` | Deadline checks against a fixed snapshot date, source receipts, and missing policy terms |
| `job-application` | A draft grounded in supplied experience, with unsupported requirements marked for review |
| `pantry-meal-plan` | A seven-day menu, pantry quantities used, and a consolidated shopping list |
| `volunteer-roster` | Uncovered shifts, double bookings, and an unsent reminder |

The spreadsheet-to-draft example has its own `make rust-demo` command.

## Local browser preview

With Node 22.22.2, run `npm --prefix apps/ui ci --ignore-scripts` to install the locked UI dependencies, then run `make browser-demos`. Open the printed loopback URL, pair, then choose an example and select **Run example**. Run history preserves the report until the launcher stops and removes its temporary state.

On Linux, run `make browser-setup` to review the local prerequisites for spreadsheet imports. After pairing, the setup view shows the storage check, Docker's reported capacity, and actions for any check that is blocked. The bundled examples are available during setup. After changing a prerequisite, restart the setup preview to rerun the checks.

Open **Local CPU evaluation** to see the preview process's platform, Linux's available-memory estimate, and any cgroup v2 headroom visible to the process. The two pinned GGUF candidates show their exact file sizes, license IDs, and evaluation status.

To keep completed demo reports across browser sessions, choose a private state directory on the local filesystem. Pair again after each restart and reopen the saved runs from history.

```sh
make browser-preview-assets
python3 -m scripts.launch_preview --demos-only --state-dir "$HOME/oouu-demo-state"
```

Run `python3 -m scripts.launch_preview --preflight --demos-only --state-dir "$HOME/oouu-demo-state"` to check loopback access and commit a disposable SQLite transaction on the selected filesystem before building the preview. Add `--imports` to check the local Docker worker prerequisites. Omit `--demos-only` and `--state-dir` to check the Compose preview's host prerequisites. A new state path is checked in its parent directory and appears only when the preview launches.

If the preview cannot start because the state directory is full or already in use, the launcher gives recovery instructions before showing a pairing code. It also explains when the saved journal needs a compatible app version or a verified state copy.

To back up saved runs, stop the preview and copy its state into a fresh directory under an existing backup folder. The command prints the path after verifying the journal and its referenced reports. Run the same command on that backup to recover into a separate directory, then pass the recovered path to the launcher.

```sh
cargo build --locked -p oouu-core --bin sales_fixture
backup=$(target/debug/sales_fixture copy-state "$HOME/oouu-demo-state" /path/to/backups)
restored=$(target/debug/sales_fixture copy-state "$backup" /path/to/recovery)
python3 -m scripts.launch_preview --demos-only --state-dir "$restored"
```

On a local Linux Docker and Compose host, use `make preview-preflight` to check the engine, its reported memory capacity, the worker resource controls, and the Compose plugin. The two-service preview checks for 256 MiB of estimated headroom above existing preview reservations. Removing the containers releases their reservations, and the replay uses a fresh reservation. Install the locked UI dependencies with Node 22.22.2 and run the developer preview.

```bash
npm --prefix apps/ui ci --ignore-scripts
make compose-browser-preview
```

Open the loopback address printed in the terminal and enter the one-use pairing code. The launch command runs the bundled synthetic sales fixture, verifies the saved result, and removes its Compose project before serving the report and unsent draft alongside the other examples. Press Ctrl-C to close the service and remove the temporary artifacts.

To review an existing fixture journal, build with `npm --prefix apps/ui run build` and run `cargo run --locked -p oouu-api -- 8787 /path/to/artifacts apps/ui/dist`. Run history shows live cancellation requests for active fixture runs and verified previews for completed runs.

To keep demo history between sessions, supply a private local artifact directory and append `--run-demos` to that service command. On startup the dispatcher marks abandoned runs as interrupted and processes demos still queued. Select **Retry** beside an interrupted bundled workflow to queue a new run with the same template and inputs. The new entry shows its original run in history. Each interrupted run can have one follow-up.

If the journal runs out of storage while saving your request, free space on the state directory's drive and try the same action again. If saving a demo result stalls, refresh run history after freeing space. The dispatcher resumes queued work and marks the unfinished run as interrupted, so you can choose **Retry**. On Linux with user and mount namespaces enabled, `make preview-storage-check` verifies both cases on a disposable 1 MiB filesystem.

Run `npm --prefix apps/ui exec --offline -- playwright install chromium` once to provision the test browser, then run `make ui-preview-check` for contract and Chromium tests. Guided consumer setup, recovery of production model workers, and qualified model selection remain release work.

### Import a sales file

On a non-root Linux account with a local Docker engine, run `make browser-imports`. Pair the browser, choose `examples/sales-previous.fixture.csv` under **Summarize a sales file**, then select **Summarize file** and **Check import**. The summary shows two rows, MXN 3.50, and the source SHA-256 digest.

Choose `examples/sales-mapped.fixture.csv` to see MXN 0.09 and the headings matched to order ID, currency, and sale amount. The summary shows these headings when the import uses an alias or a different column order.

After checking the result, open **Review report** and select **Download report (.txt)**. The file includes the exact total, source digest, original headings, source lines or worksheet rows, and calculation contract. Your browser controls where it saves the file.

Open **Review email draft** to see the subject and verified report body. Use **Download email draft (.txt)** to save both together. Copy them into your email app and choose a recipient there. Reopening a retained receipt makes the same draft available.

Generate an XLSX demo and a cached-formula example in a private temporary folder.

```sh
samples=$(mktemp -d)
python3 -m scripts.sales_xlsx_fixture > "$samples/sales-values.xlsx"
python3 -m scripts.sales_xlsx_fixture --cached-formula > "$samples/sales-cached-formula.xlsx"
printf '%s\n' "$samples"
```

Select `sales-values.xlsx` to verify MXN 0.09 or `sales-cached-formula.xlsx` to see the import rejected. Files use the CSV or value-only XLSX contract above. The launcher checks current memory before starting a fresh offline worker. If the import is refused for low memory, free memory and select the spreadsheet again in the same session. The default preview keeps the latest receipt in session memory.

To keep the latest receipt and verified summary across restarts, start the preview with a persistent private state directory.

```sh
make browser-import-assets
python3 -m scripts.launch_preview --demos-only --imports --state-dir "$HOME/oouu-import-preview"
```

Restart that command with the same state directory and Docker engine. The launcher reclaims any abandoned worker before opening the next paired session. Pair again to reopen the saved summary or see that the latest import was interrupted. Select the spreadsheet again to retry an interrupted import. Each new accepted import replaces the previous receipt.

The private journal retains the receipt and verified summary. Selected file bytes stay in memory during processing. The state backup command includes the retained receipt and verifies its summary before publishing the copy.

If storage fills before the preview can accept a retained import, free space on the state directory's drive and select **Summarize file** again. The previous verified summary stays available.

If saving an accepted import stalls for lack of storage, free space and select **Check import**. The preview retries saving the verified result during the same session. After a restart, reselect the file if the receipt is interrupted.

Run `make browser-imports-check` on the same Linux Docker host with the test Chromium installed. It verifies that a competing session can retry after recovery releases an abandoned worker's reservation. It also verifies saved results after restart, both spreadsheet formats, and cached-formula rejection.

## Delivery boundaries

The project name is descriptive and provisional. See the [source license](LICENSE). Upstream inference engines, models, dependencies, and Docker Desktop have their own terms. Public availability of weights does not establish redistribution or commercial-use permission.

All durations, model-size tiers, throughput budgets, coverage thresholds, and release gates are **planning proposals unless explicitly identified as measured in the validation report**. Research URLs and limitations are recorded in [sources](docs/SOURCES.md).
