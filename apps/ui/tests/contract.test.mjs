import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  checkImportId, parseDemoCatalogue, parseDemoReport, parseImportAvailability, parseImportReceipt,
  parseModelDownload, parsePreview, parseRunHistory, parseSession, parseSetupReport, parseStart, statusLabels,
} from "../dist/contract.js";

const fixture = JSON.parse(readFileSync(new URL("../../../quality/demo-result.json", import.meta.url), "utf8"));
const parseRuns = (value) => parseRunHistory(value).runs;

test("validates setup evidence and keeps blocked checks independent", () => {
  assert.equal(parseSetupReport({ report: null }), undefined);
  const docker = {
    engine_version: "28.5.2", engine_memory_bytes: 536870912, required_container_memory_bytes: 134217728,
  };
  const report = {
    schema_version: 1,
    storage: { status: "blocked", action: "Free space for OOUU." },
    docker: { status: "passed", details: docker },
  };
  assert.deepEqual(parseSetupReport({ report }), {
    storage: { status: "blocked", action: "Free space for OOUU." },
    docker: { status: "passed", details: {
      engineVersion: "28.5.2", engineMemoryBytes: 536870912, workerMemoryBytes: 134217728,
    } },
  });
  const state = (available_bytes) => ({ status: "passed", details: { available_bytes } });
  const blocked = { status: "blocked", action: "Start the local engine." };
  assert.deepEqual(parseSetupReport({ report: { ...report, storage: state(1024), docker: blocked } }), {
    storage: { status: "passed", details: { availableBytes: 1024 } }, docker: blocked,
  });

  for (const change of [
    { schema_version: 2 },
    { storage: state("1024") }, { storage: state(1.5) }, { storage: state(-1) },
    { storage: { status: "pending" } },
    { storage: { status: "blocked", action: 42 } },
    { storage: { status: "blocked", action: " " } },
    ...[{ engine_version: " " }, { required_container_memory_bytes: 0 }, { engine_memory_bytes: 0 }]
      .map((details) => ({ docker: { status: "passed", details: { ...docker, ...details } } })),
  ]) {
    assert.throws(() => parseSetupReport({ report: { ...report, ...change } }), /invalid response/);
  }
});

test("shows packaged model storage independently of host setup", () => {
  const details = { directory: "/models", available_bytes: 536870912 };
  const report = { schema_version: 1, mode: "packaged", model_storage: { status: "passed", details } };
  assert.deepEqual(parseSetupReport({ report }), {
    mode: "packaged",
    modelStorage: { status: "passed", details: { directory: "/models", availableBytes: 536870912 } },
  });
  assert.throws(() => parseSetupReport({ report: { ...report, mode: "custom" } }), /invalid response/);
  assert.throws(() => parseSetupReport({ report: { ...report, model_storage: null } }), /invalid response/);
});

test("keeps CPU setup estimates and candidate file sizes distinct", () => {
  const report = {
    schema_version: 1,
    storage: { status: "passed", details: { available_bytes: 536870912 } },
    docker: { status: "blocked", action: "Start the local engine." },
  };
  const hardware = {
    os: "linux", architecture: "x86_64",
    memory: { proc_available_bytes: 1073741824, visible_cgroup: { status: "limited", headroom_bytes: 0 } },
  };
  const candidate = {
    qualification: "candidate", id: "qwen2.5-1.5b-instruct-q4-k-m", license_id: "Apache-2.0",
    size_bytes: 1117320736,
  };
  const payload = { report, hardware, evaluation_candidates: [candidate] };
  const parsed = parseSetupReport(payload);
  assert.deepEqual(parsed.hardware, {
    os: "linux", architecture: "x86_64", availableBytes: 1073741824,
    visibleCgroup: { status: "limited", headroomBytes: 0 },
  });
  assert.deepEqual(parsed.evaluationCandidates, [
    { id: candidate.id, licenseId: "Apache-2.0", sizeBytes: candidate.size_bytes },
  ]);
  const recommendation = {
    status: "recommended", candidate_id: candidate.id, estimated_memory_bytes: 2400000000,
  };
  assert.deepEqual(parseSetupReport({ ...payload, evaluation_recommendation: recommendation }).evaluationRecommendation, {
    status: "recommended", candidateId: candidate.id, estimatedMemoryBytes: 2400000000,
  });
  assert.equal(parseSetupReport({
    ...payload, evaluation_recommendation: { status: "unavailable", reason: "unknown_memory" },
  }).evaluationRecommendation.status, "unavailable");
  assert.equal(parseSetupReport({
    ...payload, evaluation_recommendation: { status: "unavailable", reason: "insufficient_storage" },
  }).evaluationRecommendation.explanation, "Free space in the model folder for a candidate that fits your available memory.");

  for (const status of ["unknown", "no_visible_limit"]) {
    const unavailable = { ...hardware, memory: { proc_available_bytes: null, visible_cgroup: { status } } };
    const { hardware: observations } = parseSetupReport({ ...payload, hardware: unavailable });
    assert.equal(observations.availableBytes, null);
    assert.deepEqual(observations.visibleCgroup, { status });
  }
  for (const change of [
    { hardware: { ...hardware, memory: { ...hardware.memory, visible_cgroup: { status: "unbounded" } } } },
    { hardware: { ...hardware, memory: { ...hardware.memory, visible_cgroup: { status: "limited" } } } },
    { evaluation_candidates: candidate },
    { evaluation_candidates: [{ ...candidate, qualification: "qualified" }] },
    { evaluation_candidates: [{ ...candidate, size_bytes: 0 }] },
    { evaluation_recommendation: { ...recommendation, candidate_id: "unknown-model" } },
    { evaluation_recommendation: { ...recommendation, estimated_memory_bytes: 0 } },
    { evaluation_recommendation: { status: "unavailable", reason: "toString" } },
    { evaluation_recommendation: { status: "unsupported" } },
  ]) {
    assert.throws(() => parseSetupReport({ ...payload, ...change }), /invalid response/);
  }
});

test("validates model storage and bounded download progress", () => {
  const blocked = { status: "blocked", action: "Choose writable storage." };
  const report = { schema_version: 1, storage: blocked, docker: blocked };
  const details = { directory: "/fixture/models", available_bytes: 1024 };
  assert.deepEqual(parseSetupReport({ report: { ...report, model_storage: blocked } }).modelStorage, blocked);
  const modelStorage = (values) => ({ ...report, model_storage: { status: "passed", details: values } });
  assert.deepEqual(parseSetupReport({ report: modelStorage(details) }).modelStorage, {
    status: "passed", details: { directory: "/fixture/models", availableBytes: 1024 },
  });
  assert.throws(() => parseSetupReport({ report: modelStorage({ ...details, directory: "relative" }) }), /invalid response/);

  const progress = { status: "paused", received_bytes: 512, size_bytes: 1024 };
  assert.deepEqual(parseModelDownload(progress, 1024), { status: "paused", receivedBytes: 512 });
  for (const status of ["saved", "verified"]) {
    assert.deepEqual(parseModelDownload({ ...progress, status, received_bytes: 1024 }, 1024), { status, receivedBytes: 1024 });
    assert.throws(() => parseModelDownload({ ...progress, status }, 1024), /invalid response/);
  }
  for (const invalid of [{ status: "unknown" }, { size_bytes: 1025 }, { received_bytes: 1025 }, { received_bytes: -1 }]) {
    assert.throws(() => parseModelDownload({ ...progress, ...invalid }, 1024), /invalid response/);
  }
});

test("keeps storage availability separate from committed run status", () => {
  assert.deepEqual(parseRunHistory({ runs: [] }), { runs: [], storageExhausted: false });
  assert.deepEqual(parseRunHistory({ runs: [], storage_exhausted: true }), { runs: [], storageExhausted: true });
  assert.throws(() => parseRunHistory({ runs: [], storage_exhausted: "yes" }), /invalid response/);
});

test("validates pairing without accepting alternate encodings", () => {
  const token = "A".repeat(43);
  assert.equal(parseSession({ token }), token);
  for (const value of [null, [], "", {}, { token: "+" + token.slice(1) }, { token: token + "=" }]) {
    assert.throws(() => parseSession(value), /invalid response/);
  }
});

test("keeps large run identifiers as decimal strings", () => {
  const id = "9223372036854775807";
  for (const status of Object.keys(statusLabels)) {
    assert.deepEqual(parseRuns({ runs: [{ id, status, workflow_id: "public-fixture" }] }),
      [{ id, status, workflowId: "public-fixture", report: "sales", retryable: false, retryOf: null }]);
  }
  assert.deepEqual(parseRuns({ runs: [] }), []);
  assert.throws(() => parseRuns({ runs: null }), /invalid response/);
  assert.throws(() => parseRuns({ runs: Array(51).fill(null) }), /invalid response/);
  assert.throws(() => parseRuns({ runs: [{ id, status: "running", workflow_id: "sample", report: "unknown" }] }), /invalid response/);
  for (const [invalidId, status, workflow] of [
    [42, "running", "sample"],
    ["01", "running", "sample"],
    ["9223372036854775808", "running", "sample"],
    [id, 0, "sample"],
    [id, "toString", "sample"],
    [id, "succeeded", "x".repeat(65_537)],
  ]) {
    assert.throws(() => parseRuns({ runs: [{ id: invalidId, status, workflow_id: workflow }] }),
      /invalid response/);
  }
});

test("requires interrupted demos for retry actions and validates parent IDs", () => {
  const run = {
    id: "9223372036854775807", status: "interrupted", workflow_id: "repair-quotes", report: "demo",
    retryable: true, retry_of: "9223372036854775806",
  };
  const parse = (overrides) => parseRuns({ runs: [{ ...run, ...overrides }] })[0];
  assert.deepEqual(parse({}), {
    id: run.id, status: "interrupted", workflowId: "repair-quotes", report: "demo",
    retryable: true, retryOf: run.retry_of,
  });
  assert.equal(parse({ retry_of: null }).retryOf, null);
  assert.equal(parse({ retryable: false, status: "succeeded" }).retryOf, run.retry_of);
  assert.equal(parse({ retryable: false, report: "sales" }).retryOf, run.retry_of);
  for (const overrides of [
    { retryable: "true" },
    { status: "succeeded" },
    { report: "sales", retry_of: null },
    { retry_of: run.id },
    { retry_of: "01" },
  ]) {
    assert.throws(() => parse(overrides), /invalid response/);
  }
});

test("checks demo templates, request IDs, and replay provenance", () => {
  const template = { id: "repair-quotes", title: "Compare repair quotes" };
  assert.deepEqual(parseDemoCatalogue({ demos: [template] }), [template]);
  for (const demos of [true, [{ ...template, id: "../state" }], [{ ...template, id: 2 }]]) {
    assert.throws(() => parseDemoCatalogue({ demos }), /invalid response/);
  }
  assert.equal(parseStart({ id: "1" }), "1");
  assert.throws(() => parseStart({ id: 1 }), /invalid response/);
  const digest = "a".repeat(64);
  const report = {
    schema_version: 1, template: template.id, title: template.title,
    sources: [{ name: "repair-quotes.txt", sha256: digest }], result: { quotes: [] },
  };
  assert.deepEqual(parseDemoReport(report, template.id).sources, [{ name: "repair-quotes.txt", digest }]);
  for (const change of [
    { schema_version: 2 }, { template: "family-week" }, { sources: {} },
    { sources: [{ name: "sample", sha256: "?" }] }, { result: ["quotes"] },
  ]) {
    assert.throws(() => parseDemoReport({ ...report, ...change }, template.id), /invalid response/);
  }
});

test("reads exact amounts and an unsent draft", () => {
  const value = parsePreview(fixture);
  assert.equal(value.total, "10.00");
  assert.equal(value.currency, "MXN");
  assert.equal(value.rows, 4);
  assert.equal(value.sourceDigest, fixture.source_sha256);
  assert.equal(value.body, fixture.draft.body);
  for (const overrides of [
    { draft: { ...fixture.draft, state: "SENT" } },
    { draft: null },
    { email: "sent" },
    { currency: "mxn" },
    { total: "1e9" },
    { source_sha256: "?" },
    { rows: "4" },
    { rows: 4.5 },
    { rows: -1 },
  ]) {
    assert.throws(() => parsePreview({ ...fixture, ...overrides }), /invalid response/);
  }
});

test("binds uploads to their receipts and validates the summary before rendering", () => {
  assert.deepEqual(parseImportAvailability({ enabled: true }), { enabled: true });
  assert.deepEqual(parseImportAvailability({ enabled: false }), { enabled: false });
  const latest = "a".repeat(32);
  assert.deepEqual(parseImportAvailability({ enabled: true, latest }), { enabled: true, latest });
  assert.throws(() => parseImportAvailability({ enabled: "true" }), /invalid response/);
  for (const value of [{ enabled: false, latest }, { enabled: true, latest: 42 }, { enabled: true, latest: "../runs" }]) {
    assert.throws(() => parseImportAvailability(value), /invalid response/);
  }
  const key = "a".repeat(32);
  checkImportId({ id: key }, key);
  assert.throws(() => checkImportId({ id: "other" }, key), /invalid response/);

  assert.deepEqual(parseImportReceipt({ status: "running" }), { status: "running", storageExhausted: false });
  assert.deepEqual(parseImportReceipt({ status: "running", storage_exhausted: true }),
    { status: "running", storageExhausted: true });
  assert.throws(() => parseImportReceipt({ status: "running", storage_exhausted: "yes" }), /invalid response/);
  for (const status of ["rejected", "interrupted", "low_memory"]) {
    assert.deepEqual(parseImportReceipt({ status }), { status });
  }
  assert.deepEqual(parseImportReceipt({ status: "unavailable" }), { status: "unavailable", retryAllowed: false });
  assert.deepEqual(parseImportReceipt({ status: "unavailable", retry_allowed: true }), {
    status: "unavailable", retryAllowed: true,
  });
  assert.throws(() => parseImportReceipt({ status: "unavailable", retry_allowed: "true" }), /invalid response/);
  const summary = { rows: 2, total: "-0.09", currency: "MXN", source_sha256: "b".repeat(64) };
  const report = "Sales summary\n\nTotal: MXN -0.09\n";
  assert.deepEqual(parseImportReceipt({ status: "complete", summary, report }), {
    status: "complete", rows: 2, total: "-0.09", digest: summary.source_sha256, report,
  });
  const draft = { state: "DRAFT", subject: "Sales summary", body: report };
  assert.deepEqual(parseImportReceipt({ status: "complete", summary, report, draft }), {
    status: "complete", rows: 2, total: "-0.09", digest: summary.source_sha256, report,
    draft: { subject: draft.subject, body: report },
  });
  for (const invalid of [
    null,
    { ...draft, recipient: "fixture@example.invalid" },
    { ...draft, state: "APPROVED" },
    { ...draft, subject: "Sales summary\nTo: fixture@example.invalid" },
    { ...draft, body: report.replace("-0.09", "0.09") },
  ]) {
    assert.throws(() => parseImportReceipt({ status: "complete", summary, report, draft: invalid }),
      /invalid response/);
  }
  assert.throws(() => parseImportReceipt({ status: "unknown" }), /invalid response/);
  assert.throws(() => parseImportReceipt({ status: "complete" }), /invalid response/);
  for (const change of [
    { currency: "USD" }, { rows: "2" }, { rows: 1.1 }, { rows: 0 }, { rows: 1001 },
    { total: 1 }, { total: "1e9" }, { total: "-0.00" }, { total: "0.09\n" },
    { source_sha256: null }, { source_sha256: "?" },
  ]) {
    assert.throws(() => parseImportReceipt({ status: "complete", report, summary: { ...summary, ...change } }),
      /invalid response/);
  }
  for (const invalid of [undefined, {}, "", "  \n", "x".repeat(1025)]) {
    assert.throws(() => parseImportReceipt({ status: "complete", summary, report: invalid }), /invalid response/);
  }
});

test("mapped CSV receipts require three distinct normalized source headings", () => {
  const columns = { order_id: "folio_pedido", currency: "codigo_moneda", amount: "importe_venta" };
  const summary = {
    currency: "MXN", rows: 2, total: "0.09", source_sha256: "c".repeat(64),
    csv_contract: "synthetic-sales-csv-v2", source_columns: columns,
  };
  const report = "Sales summary\n\nTotal: MXN 0.09\n";
  assert.deepEqual(parseImportReceipt({ status: "complete", summary, report }), {
    status: "complete", total: "0.09", rows: 2, digest: summary.source_sha256, report,
    sourceColumns: { orderId: "folio_pedido", currency: "codigo_moneda", amount: "importe_venta" },
  });
  for (const change of [
    { csv_contract: "synthetic-sales-csv-v1" },
    { csv_contract: undefined, xlsx_contract: "synthetic-sales-xlsx-v1" },
    { source_columns: undefined }, { source_columns: null },
    { source_columns: { ...columns, date: "fecha" } },
    { source_columns: { order_id: columns.order_id, currency: columns.currency, other: columns.amount } },
    { source_columns: { ...columns, order_id: 12 } },
    { source_columns: { ...columns, amount: "amount\n" } },
    { source_columns: { ...columns, amount: columns.order_id } },
  ]) {
    assert.throws(() => parseImportReceipt({ status: "complete", report, summary: { ...summary, ...change } }),
      /invalid response/);
  }
});
