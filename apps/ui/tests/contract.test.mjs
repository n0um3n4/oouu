import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  parseDemoCatalogue, parseDemoReport, parsePreview, parseRuns, parseSession, parseStart, statusLabels,
} from "../dist/contract.js";

const fixture = JSON.parse(readFileSync(new URL("../../../quality/demo-result.json", import.meta.url), "utf8"));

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
      [{ id, status, workflowId: "public-fixture", report: "sales" }]);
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
