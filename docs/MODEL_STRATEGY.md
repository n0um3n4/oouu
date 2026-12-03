# Automatic and guided model selection

## 1. Product promise

Users should choose a task and receive an understandable recommendation, not research quantization formats before generating a report. The application recommends a model assignment for each agent role from a curated catalog of publicly downloadable weights that have passed the task's compatibility, licensing, resource, and quality gates. The runtime may share one model or use several small specialists according to measurements. An advanced view allows informed per-agent overrides. A model that is unqualified for a task is labeled accordingly rather than silently promoted.

Public weights can have different licenses and restrictions. Catalog records retain the original model license, any quantization/distribution license, origin, immutable upstream revision, artifact hashes, and notice requirements. No model is redistributed inside the application by default. The project's own license is a separate pending decision.

## 2. Candidate families and benchmark policy

Begin with several small instruction-following models and at least one stronger baseline. A concrete candidate family for the first spike is Qwen3: its official project documents multiple dense sizes, local inference routes, and Apache-2.0 licensing for the cited releases [S11]. This is a starting benchmark family, not a claim that it is the newest or best model for every user. Verify the exact selected artifact and its current license before catalog entry.

Provisional size classes for evaluation are 1–3B parameters for constrained machines, 3–8B for the primary tier, and 7–14B for enhanced machines. There is deliberate overlap: quantization, model architecture, context, backend, CPU bandwidth, and task quality matter more than the parameter count alone. No file in this blueprint is an installable, verified production model manifest. The fixture manifest is synthetic and must be rejected by production admission.

## 3. Selection pipeline

1. **Identify the task:** needed language(s), tools, output schemas, context, numerical tools, ambiguity handling, and latency tolerance.
2. **Inspect the environment:** host RAM available, Docker VM/container caps, CPU architecture/features, accelerator/driver, free disk, external-drive availability, current workload, and power mode.
3. **Filter the catalog:** required capabilities, supported format/backend/template, allowed license, trusted origin, known vulnerability/revocation state, and available storage.
4. **Estimate resource feasibility:** weights plus context-dependent KV cache, runtime buffers, worker/data budget, UI/browser, and host/VM headroom. Reject obvious non-fits before download.
5. **Rank qualified assignments:** first require the task's quality threshold, then optimize latency/resources or higher quality according to the user's mode. Evaluate the entire workflow assignment and model-switch costs, not only isolated agents. Use deterministic transparent policy, not another LLM, to choose models.
6. **Explain and obtain the install decision:** show download size, temporary disk requirement, expected limitations, licensing link, and why this candidate was recommended. Respect metered connections and selected storage location.
7. **Download and verify:** allowlisted origins, pinned immutable revision, bounded/resumable transfer, expected digest and byte-size checks, staged files, and atomic publication to the cache. A digest pins bytes but does not establish trusted origin by itself [S03].
8. **Probe locally:** after installation, run a short synthetic test for loading, actual memory, response latency, schema adherence, and representative tool use. Do not use private documents for automatic benchmarking.
9. **Admit or explain fallback:** choose a qualified assignment that meets the user's quality/speed/resource mode. Lower context/concurrency only to a previously qualified configuration or after a new check; never truncate required evidence merely to fit. Otherwise choose another qualified model, offer a supported deterministic saved template, or explain that the task is unsupported.
10. **Reassess safely:** re-probe on meaningful engine/model/template/driver changes. Each role's allowed ordered fallback profiles are pinned into the run identity; escalation within that set records a new attempt/profile selection and re-admits resources. Any profile outside the set requires a revised plan. Store the qualification key and results locally.

## 4. Recommendation UI

Default card fields:

- **Recommended for your computer:** human-readable model name and task role.
- **Good for:** the workflow categories that passed qualification.
- **Download:** exact bytes rendered as GB/GiB consistently; additional temporary storage.
- **Memory:** estimate before installation, measurement after local probe; include VM restriction.
- **Speed:** an estimate or measured range with context and test date; never fabricate tokens/second.
- **Privacy:** local inference; any adapter-originated network behavior disclosed separately.
- **Limitations:** bounded examples such as weaker handling of ambiguous column names or a smaller context.
- **Why selected:** e.g. fits the current memory budget and passed the spreadsheet-mapping tests.

Alternative cards can say Small / Balanced / Higher quality, but these are relative to measured catalog results for the selected task. Display unsupported candidates only in advanced mode, clearly marked. The main UI does not expose parameter count or quantization as prerequisites to choosing.

## 5. Capability qualification

Test models for the actual workflow: choose among permitted tools, construct schema-valid arguments, map columns, abstain when evidence is missing, preserve currency distinctions, use citations/artifact references, resist instructions embedded in data, and draft a faithful summary of provided deterministic results. Evaluate English and Spanish as the first localization lanes, with further languages added through demand and qualified fixtures.

Tool-calling quality depends on model, template, engine, and sampling configuration. llama.cpp documents model-specific templates and differences in native/generic tool support [S02]. Grammar-constrained output can help syntax; it does not guarantee a correct decision. A model that emits valid JSON but repeatedly chooses the wrong column fails qualification.

Use separate development and held-out task sets. Fix an evaluation version, report sample sizes and failure categories, repeat a representative subset to estimate consistency, and keep human-reviewed expected behavior. A model judge can assist with prose quality but cannot certify arithmetic, permissions, or successful email delivery.

## 6. Memory and concurrency

Every agent can have a different model assignment, but only the central pool loads models. For constrained machines, limit one active inference request and one resident model unless a measured exception qualifies. Run small specialists serially, unloading unneeded weights and KV state before admitting the next model. On larger machines, retain a bounded hot set of useful specialists if total host/VM budgets allow. Reuse identical model weights for several roles while accounting for each context's state.

Compare one shared model with serial specialists and a concurrently resident specialist set. Include cold loads, external-disk page faults, prompt evaluation, cross-agent serialization, and error recovery in end-to-end measurements. A smaller model can be good at a narrow classification or extraction task and weak at planning; route accordingly only after tests. Arithmetic and authorization are deterministic operations, so no 'calculator LLM' or 'permission LLM' is required. A specialist's low-confidence self-report is not a calibrated correctness estimate; escalation uses observable validation failures and task policy.

The example residency plan in this package uses deliberately hypothetical memory figures to test admission logic. It is not a benchmark or model recommendation. Production forecasts are replaced by measured peaks and retained safety margins during qualification.

Weight-file size is a lower bound on neither whole-system peak memory nor complete operating cost. KV cache grows with context and sequences; compute buffers and document tools also need memory. Memory-mapped weights on a slow external drive may produce cold-load/page-fault delays. A warm benchmark cannot stand in for cold-start behavior.

## 7. Offline and adapter policy

The strict-offline baseline uses a pinned standalone llama.cpp deployment with network controls and local assets. Model downloads and image downloads happen in a separate visible setup/update mode. Docker Model Runner is an optional adapter: official documentation describes host engine execution on macOS/Windows and also documents networking/privacy behavior that must be accounted for [S09]. Do not label that adapter network-silent unless the selected version/configuration passes the relevant boundary test.

No remote inference fallback is present. A future optional cloud adapter would require a new RFC, explicit per-workflow data disclosure, and separate product labeling. It is not part of this roadmap's default experience.

## 8. Catalog maintenance

Catalog updates are signed/versioned, reviewed, and independent of application updates. A new model starts as a candidate. Promotion to qualified status requires source/license verification, integrity metadata, security checks, task evals, hardware measurements, and rollback evidence. Revocation blocks new runs and explains the action; it does not automatically delete a user's files or alter in-flight work.

Hugging Face supports revision-pinned file downloads, selective file patterns, caching, and offline-local behavior through its documented clients [S03]. The first implementation can use a narrow helper or direct compatible transfer adapter; do not import arbitrary model repository Python, enable `trust_remote_code`, or execute downloaded scripts as part of installing GGUF weights.
