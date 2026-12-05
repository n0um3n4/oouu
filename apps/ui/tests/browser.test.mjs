import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { once } from "node:events";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createConnection, createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import AxeBuilder from "@axe-core/playwright";
import coverage from "istanbul-lib-coverage";
import { chromium } from "playwright";
import v8ToIstanbul from "v8-to-istanbul";
import { demoLauncher, downloadSalesDraft, downloadSalesReport, previewLauncher, readPreviewSession,
  root, start } from "./browser-preview.mjs";

const dist = join(root, "apps", "ui", "dist");
const fixture = join(root, "target", "debug", "sales_fixture");
const api = join(root, "target", "debug", "oouu-api");

async function previewServer(t, directory, options = []) {
  const { child } = start(t, api, ["0", directory, dist, ...options]);
  return readPreviewSession(child);
}

async function stallRun(t, directory) {
  const ipc = join(directory, "ipc");
  mkdirSync(ipc, { mode: 0o700 });
  const path = join(ipc, "job.sock");
  const { exited } = start(t, fixture, ["isolated", path, directory]);
  const deadline = performance.now() + 5000;
  while (!existsSync(path)) {
    assert.ok(performance.now() < deadline, "fixture did not open its worker slot");
    await delay(25);
  }
  const peer = createConnection({ path, allowHalfOpen: true });
  t.after(() => peer.destroy());
  peer.resume();
  await once(peer, "end");
  peer.write("partial synthetic reply");
  return { exited };
}

async function collectApplicationCoverage(page, origin, report) {
  const entries = await page.coverage.stopJSCoverage();
  for (const script of ["app.js", "model_downloads.js", "icons.js", "workflow_editor.js", "task_library.js", "task_activity.js", "task_schedule.js", "task_folder.js", "today.js"]) {
    const entry = entries.find(({ url }) => url === `${origin}/${script}`);
    assert.ok(entry?.source, `Chromium did not report ${script}`);
    const converter = v8ToIstanbul(join(dist, script), 0, { source: entry.source });
    await converter.load();
    converter.applyCoverage(entry.functions);
    report.merge(converter.toIstanbul());
  }
}

async function importFrame(server) {
  const options = { signal: AbortSignal.timeout(5000) };
  const [peer] = await once(server, "connection", options);
  const chunks = [];
  peer.on("data", (chunk) => chunks.push(chunk));
  await once(peer, "end", options);
  return { peer, frame: Buffer.concat(chunks) };
}

async function exerciseSetup(t, context, directory, python, coverageReport) {
  const env = { ...process.env, DOCKER_HOST: `unix://${join(directory, "missing-docker.sock")}` };
  delete env.DOCKER_CONTEXT;
  const preview = await previewLauncher(t, python, [
    "-B", "-m", "scripts.launch_preview", "--setup", "--model-directory", join(directory, "models"),
  ], env);
  const page = await context.newPage();
  page.setDefaultTimeout(5000);
  await page.setViewportSize({ width: 375, height: 720 });
  const foreign = new Set();
  await page.route("**/*", (route) => {
    const origin = new URL(route.request().url()).origin;
    if (origin === preview.origin) return route.continue();
    foreign.add(origin);
    return route.abort();
  });
  const reference = "qwen2.5-1.5b-instruct-q4-k-m";
  await page.route(`${preview.origin}/api/model-downloads/${reference}`, (route) => route.fulfill({
    json: {
      status: route.request().method() === "POST" ? "verified" : "saved",
      size_bytes: 1117320736,
      received_bytes: 1117320736,
    },
  }));
  await page.coverage.startJSCoverage();
  await page.goto(preview.origin + "/#settings");
  const setup = page.getByRole("region", { name: "Linux preview setup" });
  const next = page.getByText("make browser-setup-imports", { exact: true });
  assert.equal(await setup.isVisible(), false);
  const pairing = page.getByLabel("Pairing code");
  await pairing.fill(preview.code);
  await pairing.press("Enter");
  await setup.waitFor();
  await page.locator("#workspace-title:focus").waitFor();
  assert.match(await page.locator("#setup-storage").textContent(), /^Local write verified\./);
  assert.match(await page.locator("#setup-docker").textContent(), /^Action needed\. .*Docker/);
  assert.equal(await next.isVisible(), false);
  assert.equal(await page.getByRole("link", { name: "Settings", exact: true }).getAttribute("aria-current"), "page");
  assert.equal(await page.getByLabel("Sales spreadsheet").isVisible(), false);
  const evaluation = page.getByText("Local CPU evaluation", { exact: true });
  await evaluation.press("Enter");
  await page.getByRole("heading", { name: "Evaluation models" }).waitFor();
  const models = page.locator("#setup-model-list li");
  assert.equal(await models.count(), 2);
  for (const [index, id, size] of [
    [0, "qwen2.5-0.5b-instruct-q4-k-m", 491400032],
    [1, "qwen2.5-1.5b-instruct-q4-k-m", 1117320736],
  ]) {
    const bytes = await page.evaluate((value) => value.toLocaleString(), size);
    const model = models.nth(index);
    assert.equal(await model.locator("strong").textContent(), id);
    assert.equal(await model.locator(".model-spec span").getAttribute("title"), `${bytes} bytes`);
    assert.match(await model.locator(".model-spec").textContent(), /MiB · Apache-2\.0 · Evaluation candidate$/);
  }
  assert.match(await page.locator("#setup-model-storage").textContent(), /^Download from Hugging Face to /);
  await exerciseModelDownload(page, preview.origin, models.first());
  await models.nth(1).getByRole("button", { name: `Verify saved file for ${reference}` }).click();
  await models.nth(1).getByText("Verified and saved.", { exact: true }).waitFor();
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  assert.deepEqual((await new AxeBuilder({ page }).include("#setup-guide").analyze()).violations, []);
  await collectApplicationCoverage(page, preview.origin, coverageReport);

  const report = {
    schema_version: 1,
    storage: { status: "passed", details: { available_bytes: 268435456 } },
    docker: { status: "passed", details: {
      engine_version: "28.5.2", engine_memory_bytes: 536870912, required_container_memory_bytes: 134217728,
    } },
  };
  const hardware = {
    os: "linux", architecture: "x86_64",
    memory: {
      proc_available_bytes: 1073741824,
      visible_cgroup: { status: "limited", headroom_bytes: 67108864 },
    },
  };
  const advice = { status: "unavailable", reason: "insufficient_memory" };
  const setupResponse = { report, hardware, evaluation_recommendation: advice };
  await page.route(`${preview.origin}/api/setup`, (route) => route.fulfill({ json: setupResponse }));
  await page.coverage.startJSCoverage();
  await page.reload();
  await next.waitFor();
  assert.equal(await page.locator("#setup-docker").textContent(),
    "Docker 28.5.2 reports 512 MiB total. The import worker needs 128 MiB.");
  await evaluation.press("Enter");
  const observedMiB = await page.evaluate(() => (1024).toLocaleString());
  assert.equal(await page.locator("#setup-linux-memory").textContent(), `${observedMiB} MiB`);
  assert.equal(await page.locator("#setup-cgroup-memory").textContent(), "64 MiB");
  assert.equal(await page.locator("#setup-models").isVisible(), false);
  assert.equal(await page.locator("#setup-evaluation-advice").textContent(),
    "Free memory to evaluate one of the pinned models.");
  await collectApplicationCoverage(page, preview.origin, coverageReport);

  report.storage = { status: "blocked", action: "Free space for OOUU." };
  report.model_storage = { status: "blocked", action: "Choose a model folder you own." };
  hardware.memory = { proc_available_bytes: null, visible_cgroup: { status: "no_visible_limit" } };
  const candidateId = "qwen2.5-1.5b-instruct-q4-k-m";
  setupResponse.evaluation_candidates = [{
    id: candidateId, qualification: "candidate", license_id: "Apache-2.0", size_bytes: 1117320736,
  }];
  setupResponse.evaluation_recommendation = {
    status: "recommended", candidate_id: candidateId, estimated_memory_bytes: 512 * 1024 * 1024,
  };
  await page.coverage.startJSCoverage();
  await page.reload();
  await page.getByText("Action needed. Free space for OOUU.", { exact: true }).waitFor();
  assert.equal(await next.isVisible(), false);
  await evaluation.press("Enter");
  assert.equal(await page.locator("#setup-linux-memory").textContent(), "Unknown");
  assert.equal(await page.locator("#setup-cgroup-memory").textContent(), "No limit visible");
  assert.equal(await page.locator("#setup-evaluation-advice").textContent(),
    `For CPU evaluation, try ${candidateId}. Estimated memory needed is 512 MiB.`);
  assert.equal(await page.locator("#setup-model-storage").textContent(), "Choose a model folder you own.");
  assert.equal(await page.locator("#setup-model-list button").count(), 0);
  await collectApplicationCoverage(page, preview.origin, coverageReport);
  const candidate = setupResponse.evaluation_candidates[0];
  await page.unroute(`${preview.origin}/api/setup`);
  await page.route(`${preview.origin}/api/setup`, (route) => route.fulfill({ json: {
    report: { schema_version: 1, mode: "packaged",
      model_storage: { status: "passed", details: { directory: "/models", available_bytes: 1073741824 } } },
    evaluation_candidates: [candidate],
  } }));
  await page.route(`${preview.origin}/api/model-downloads/${candidate.id}`, (route) =>
    route.fulfill({ json: { status: "ready", received_bytes: 0, size_bytes: candidate.size_bytes } }));
  await page.coverage.startJSCoverage();
  await page.reload();
  await page.getByRole("button", { name: "Download for " + candidate.id }).waitFor();
  assert.equal(await page.locator("#setup-docker").isVisible(), false);
  assert.equal(await page.locator("#setup-hardware").isVisible(), false);
  await collectApplicationCoverage(page, preview.origin, coverageReport);
  assert.deepEqual([...foreign], []);
  await preview.stop();
}

async function exerciseModelDownload(page, origin, model) {
  const path = "/api/model-downloads/qwen2.5-0.5b-instruct-q4-k-m";
  const posted = [];
  let status = "ready";
  const size = 491400032;
  const modelAction = (label) => model.getByRole("button", { name: new RegExp(`^${label} for `) });
  await modelAction("Download").waitFor();
  await page.route(`${origin}${path}**`, async (route) => {
    assert.ok(route.request().headers().authorization?.startsWith("Bearer "));
    if (route.request().method() === "POST") {
      const nextPath = new URL(route.request().url()).pathname;
      posted.push(nextPath);
      assert.equal(route.request().postData(), null);
      if (posted.length === 1) {
        await route.fulfill({ status: 503, json: {} });
        return;
      }
      status = nextPath.endsWith("/pause") ? "pausing" : posted.length === 2 ? "downloading" : "verified";
    } else if (status === "pausing") {
      status = "paused";
    }
    const received = status === "ready" ? 0 : status === "verified" ? size : 4 * 1024 * 1024;
    await route.fulfill({ json: { status, size_bytes: size, received_bytes: received } });
  });
  assert.deepEqual(posted, []);
  await modelAction("Download").click();
  await modelAction("Check download").click();
  await modelAction("Download").click();
  await model.getByText("Downloading…", { exact: true }).waitFor();
  assert.equal(await model.locator("progress").getAttribute("value"), "4194304");
  await modelAction("Pause download").click();
  await model.getByText("Pausing…", { exact: true }).waitFor();
  await modelAction("Resume download").click();
  await model.getByText("Verified and saved.", { exact: true }).waitFor();
  assert.equal(await model.getByRole("button").count(), 0);
  assert.deepEqual(posted, [path, path, `${path}/pause`, path]);
}

async function exerciseImports(t, context, directory, report) {
  const socket = join(directory, "imports.sock");
  const peers = new Set();
  const broker = createServer({ allowHalfOpen: true }, (peer) => {
    peers.add(peer);
    peer.once("close", () => peers.delete(peer));
  });
  t.after(() => {
    for (const peer of peers) peer.destroy();
    broker.close();
  });
  broker.listen(socket);
  await once(broker, "listening");
  chmodSync(socket, 0o600);
  const { origin, code } = await previewServer(t, directory, ["--import-socket", socket]);
  const page = await context.newPage();
  page.setDefaultTimeout(5000);
  await page.coverage.startJSCoverage();
  await page.goto(origin + "/#tasks");
  const file = page.getByLabel("Sales spreadsheet");
  const submit = page.getByRole("button", { name: "Summarize file" });
  const check = page.getByRole("button", { name: "Check import" });
  const reportText = page.locator("#import-report-text");
  const download = page.locator("#download-import-report");
  const draftBody = page.locator("#import-draft-body");
  const draftDownload = page.locator("#download-import-draft");
  const message = (text) => page.getByText(text, { exact: true });
  assert.equal(await file.isVisible(), false);
  const pairingCode = page.getByLabel("Pairing code");
  await pairingCode.fill(code);
  await pairingCode.press("Enter");
  const choose = (name, buffer) => file.setInputFiles({ name, mimeType: "application/octet-stream", buffer });
  for (const [name, buffer, warning] of [
    ["wrong.xls", Buffer.from("fixture"), "Choose a CSV or XLSX file."],
    ["empty.csv", Buffer.alloc(0), "Choose a nonempty spreadsheet up to 1 MiB."],
    ["large.csv", Buffer.alloc(1024 * 1024 + 1), "Choose a nonempty spreadsheet up to 1 MiB."],
  ]) {
    await choose(name, buffer);
    await submit.click();
    await message(warning).waitFor();
  }

  const snapshot = readFileSync(join(root, "examples", "sales-mapped.fixture.csv"));
  const digest = createHash("sha256").update(snapshot).digest("hex");
  const routePath = `${origin}/api/sales-import/csv`;
  await choose("Selected fixture.CSV", snapshot);
  let receiptUrl;
  await page.route(routePath, async (route) => {
    const accepted = await route.fetch();
    assert.equal(accepted.status(), 202);
    const { id } = await accepted.json();
    assert.match(id, /^[0-9a-f]{32}$/);
    receiptUrl = `${origin}/api/sales-import/${id}`;
    await route.abort();
  });
  const uploaded = importFrame(broker);
  await submit.click();
  await message("Could not confirm the upload. Check import for a receipt.").waitFor();
  await page.unroute(routePath);
  const { peer, frame } = await uploaded;
  assert.deepEqual(frame, Buffer.concat([Buffer.from("sales.csv.v1\n"), snapshot]));
  await check.click();
  await message("Import is running. Check again in a moment.").waitFor();
  const receiptRoute = `${origin}/api/sales-import/*`;
  await page.route(receiptRoute, (route) => route.fulfill({ json: { status: "running", storage_exhausted: true } }));
  await check.click();
  await message("Free space where OOUU saves imports, then check import again.").waitFor();
  assert.ok(await check.isVisible());
  assert.ok(await submit.isDisabled());
  assert.equal(await page.locator("#import-summary").isVisible(), false);
  assert.equal(await download.getAttribute("href"), null);
  assert.equal(await draftDownload.getAttribute("href"), null);
  await page.unroute(receiptRoute);
  const workerSummary = {
    currency: "MXN", total: "0.09", rows: 2, source_sha256: digest,
    source_lines: [2, 3], csv_contract: "synthetic-sales-csv-v2",
    source_columns: { order_id: "folio_pedido", currency: "codigo_moneda", amount: "importe_venta" },
  };
  peer.end(`ok\n${JSON.stringify(workerSummary)}`);

  async function checkUntil(text) {
    const deadline = performance.now() + 5000;
    while (!(await message(text).isVisible())) {
      assert.ok(performance.now() < deadline, `Expected import status ${text}`);
      await check.click();
      await page.locator("#import-controls:enabled").waitFor();
    }
  }

  await checkUntil("Sales summary verified.");
  assert.equal(await page.locator("#import-total").textContent(), "MXN 0.09");
  assert.equal(await page.locator("#import-rows").textContent(), "2");
  assert.equal(await page.locator("#import-digest").textContent(), digest);
  const columns = page.locator("#import-columns");
  assert.equal(await columns.isVisible(), false);
  await page.locator("#import-evidence > summary").click();
  const headings = ["folio_pedido", "codigo_moneda", "importe_venta"];
  assert.ok(await columns.isVisible());
  assert.deepEqual(await columns.locator("dd").allTextContents(), headings);
  const expectedReport = [
    "Sales summary", "", "Total: MXN 0.09", "Rows: 2", `Source SHA-256: ${digest}`,
    "CSV lines: 2-3", "Contract: synthetic-sales-csv-v2", "Order ID column: folio_pedido",
    "Currency column: codigo_moneda", "Sale amount column: importe_venta", "",
  ].join("\n");
  assert.equal(await downloadSalesReport(page), expectedReport);
  assert.equal(await reportText.textContent(), expectedReport);
  const expectedDraft = `Subject: Sales summary\n\n${expectedReport}`;
  assert.equal(await downloadSalesDraft(page), expectedDraft);
  assert.ok(await page.getByText("Add a recipient in your email app", { exact: true }).isVisible());
  assert.equal(await page.locator("#import-draft-subject").textContent(), "Sales summary");
  assert.equal(await draftBody.textContent(), expectedReport);
  assert.ok(receiptUrl);
  assert.equal((await page.request.get(receiptUrl)).status(), 401);
  await collectApplicationCoverage(page, origin, report);
  await page.coverage.startJSCoverage();
  await page.reload();
  await message("Sales summary verified.").waitFor();
  assert.equal(await page.locator("#import-digest").textContent(), digest);
  assert.deepEqual(await columns.locator("dd").allTextContents(), headings);
  await page.getByText("Review report", { exact: true }).press("Enter");
  assert.equal(await reportText.textContent(), expectedReport);
  assert.equal(await downloadSalesDraft(page), expectedDraft);
  await page.setViewportSize({ width: 375, height: 720 });
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  const { violations } = await new AxeBuilder({ page }).analyze();
  assert.deepEqual(violations.map(({ id }) => id), []);

  await page.route(routePath, (route) => route.fulfill({ status: 507 }));
  await choose("retry.csv", snapshot);
  await submit.click();
  await message("Free space where OOUU saves imports, then summarize the file again.").waitFor();
  assert.ok(await submit.isEnabled());
  assert.equal(await check.isVisible(), false);
  assert.equal(await page.locator("#import-total").textContent(), "MXN 0.09");
  assert.ok(await download.isVisible());
  assert.ok(await draftDownload.isVisible());
  await page.unroute(routePath);

  await page.route(routePath, (route) => route.abort());
  await submit.click();
  await check.click();
  await message("No receipt is available for this upload. You can summarize the file again.").waitFor();
  await page.unroute(routePath);

  const wrongTotal = `ok\n${JSON.stringify({ ...workerSummary, total: "0.10" })}`;
  for (const [format, reply, status] of [
    ["xlsx", "rejected\n", "Could not verify a summary. Check the spreadsheet format and values."],
    ["xlsx", "low_memory\n", "Not enough memory to start the import. Free memory and select the spreadsheet again."],
    ["csv", wrongTotal, "The import could not finish. Restart the import preview to try again."],
  ]) {
    const sheet = format === "csv" ? snapshot : Buffer.from("invalid workbook fixture");
    await choose(`bad.${format}`, sheet);
    const request = importFrame(broker);
    await submit.click();
    await message("Upload accepted. Check import to see the result.").waitFor();
    const { peer: worker, frame: bytes } = await request;
    assert.deepEqual(bytes, Buffer.concat([Buffer.from(`sales.${format}.v1\n`), sheet]));
    worker.end(reply);
    await checkUntil(status);
  }
  assert.ok(await submit.isDisabled());
  assert.equal(await page.locator("#import-summary").isVisible(), false);
  assert.deepEqual(await columns.locator("dd").allTextContents(), ["", "", ""]);
  assert.equal(await download.getAttribute("href"), null);
  assert.equal(await reportText.textContent(), "");
  assert.equal(await draftDownload.getAttribute("href"), null);
  assert.equal(await draftBody.textContent(), "");
  await collectApplicationCoverage(page, origin, report);
}

async function exerciseBrowser(t, directory, python) {
  execFileSync(fixture, [python, directory], { cwd: root, stdio: "ignore", timeout: 10_000 });
  const { origin, code } = await previewServer(t, directory);

  const browser = await chromium.launch();
  t.after(() => browser.close());
  const context = await browser.newContext();
  const page = await context.newPage();
  page.setDefaultTimeout(5000);
  const foreign = [];
  await page.route("**/*", (route) => {
    const destination = new URL(route.request().url()).origin;
    if (destination === origin) {
      return route.continue();
    }
    foreign.push(destination);
    return route.abort();
  });
  const axe = async () => {
    const { violations } = await new AxeBuilder({ page }).analyze();
    assert.deepEqual(violations.map(({ id }) => id), []);
  };
  const report = coverage.createCoverageMap();
  const startCoverage = () => page.coverage.startJSCoverage();
  const collectCoverage = () => collectApplicationCoverage(page, origin, report);
  const message = (text) => page.getByText(text, { exact: true }).waitFor();
  const refresh = page.getByRole("button", { name: "Refresh runs" });
  const view = page.getByRole("button", { name: "View preview for run 1" });
  const input = page.getByLabel("Pairing code");

  await startCoverage();
  await page.goto(origin);
  assert.equal(await page.locator(".brand").evaluate((image) => image.naturalWidth), 192);
  await page.getByRole("heading", { name: "Pair your browser" }).waitFor();
  assert.equal(await page.locator("html").evaluate((root) => getComputedStyle(root).colorScheme), "dark");
  await axe();
  await input.fill("B".repeat(43));
  await input.press("Enter");
  await message("Pairing code was rejected. Check the terminal or restart OOUU for a new code.");
  await input.fill(code);
  await input.press("Enter");
  await refresh.hover();
  assert.equal(await refresh.evaluate((node) => getComputedStyle(node, "::after").content), '"Refresh runs"');
  await page.keyboard.press("Escape");
  assert.equal(await refresh.evaluate((node) => getComputedStyle(node, "::after").content), "none");
  await view.click();
  await message("MXN 10.00");
  assert.equal(await page.getByRole("region", { name: "Linux preview setup" }).isVisible(), false);
  assert.equal(await page.getByLabel("Sales spreadsheet").isVisible(), false);
  await message("sales-preview@example.invalid");
  assert.equal(await input.inputValue(), "");
  assert.match(await page.locator("#draft-body").textContent(), /Total: MXN 10\.00/);
  await page.setViewportSize({ width: 375, height: 720 });
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await axe();

  const blob = readdirSync(directory).find((file) => file.endsWith(".blob"));
  assert.ok(blob);
  writeFileSync(join(directory, blob), "damaged synthetic preview");
  await view.click();
  await message("Could not verify this saved preview.");
  assert.equal(await page.getByText("MXN 10.00", { exact: true }).isVisible(), false);

  const stalled = await stallRun(t, directory);
  await refresh.click();
  await page.getByRole("button", { name: "Cancel for run 2" }).click();
  await message("Cancellation requested for run 2.");
  const [status, signal] = await stalled.exited;
  assert.equal(status, 1);
  assert.equal(signal, null);
  await refresh.click();
  await message("Cancelled");

  await page.route(`${origin}/api/runs`, (route) => route.fulfill({ json: { runs: [] } }));
  await refresh.click();
  await message("No runs have been recorded.");
  await page.unroute(`${origin}/api/runs`);
  await collectCoverage();

  await startCoverage();
  await page.reload();
  await view.waitFor();
  await collectCoverage();
  await page.evaluate(() => sessionStorage.setItem("oouu.preview.session", "B".repeat(43)));
  await startCoverage();
  await page.reload();
  await message("Session ended. Restart OOUU for a new pairing code.");
  await collectCoverage();
  assert.deepEqual(foreign, []);

  const stateDirectory = join(directory, "demo history");
  const demo = await demoLauncher(t, python, stateDirectory);
  const demoPage = await context.newPage();
  demoPage.setDefaultTimeout(5000);
  await demoPage.coverage.startJSCoverage();
  await demoPage.goto(demo.origin);
  const demoCode = demoPage.getByLabel("Pairing code");
  await demoCode.fill(demo.code);
  await demoCode.press("Enter");
  await demoPage.getByRole("heading", { name: "Today", exact: true }).waitFor();
  const tab = (name) => demoPage.getByRole("link", { name, exact: true });
  await demoPage.locator('.workspace-nav a[href="#today"][aria-current="page"]').waitFor();
  await tab("Activity").press("Enter");
  await demoPage.getByRole("heading", { name: "Activity", exact: true }).waitFor();
  assert.equal(new URL(demoPage.url()).hash, "#activity");
  const startButton = demoPage.getByRole("button", { name: "Run example" });
  const refreshDemos = demoPage.getByRole("button", { name: "Refresh runs" });
  const startExample = async (id) => {
    await tab("Tasks").click();
    await demoPage.getByLabel("Bundled example").selectOption(id);
    await startButton.click();
  };
  const waitForAction = async (name) => {
    const action = demoPage.getByRole("button", { name, exact: true });
    const deadline = performance.now() + 5000;
    while (!(await action.isVisible())) {
      if (performance.now() >= deadline) {
        assert.fail(`Missing ${name}. Run history is ${await demoPage.locator("#runs").innerText()}`);
      }
      await delay(50);
      await refreshDemos.click();
      await demoPage.locator("#run-controls:enabled").waitFor();
    }
    return action;
  };
  const viewDemo = async (id) => {
    await (await waitForAction(`View preview for run ${id}`)).click();
  };
  const startRoute = `${demo.origin}/api/demos/repair-quotes/run`;
  let refusedKey;
  await demoPage.route(startRoute, async (route) => {
    refusedKey = route.request().headers()["idempotency-key"];
    assert.match(refusedKey, /^[a-f0-9]{32}$/);
    await route.fulfill({ status: 507 });
  });
  await startExample("repair-quotes");
  await demoPage.getByText("Free space on the drive where OOUU saves runs, then try again.").waitFor();
  await demoPage.unroute(startRoute);
  await demoPage.route(startRoute, async (route) => {
    assert.equal(route.request().headers()["idempotency-key"], refusedKey);
    const accepted = await route.fetch();
    assert.equal(accepted.status(), 202);
    await route.abort();
  });
  await startExample("repair-quotes");
  await demoPage.getByText("The request could not be confirmed. Run the same example to retry.").waitFor();
  await demoPage.unroute(startRoute);
  await startExample("repair-quotes");
  await demoPage.getByText("Run 1 accepted. Refresh runs to see its status.").waitFor();
  const historyRoute = `${demo.origin}/api/runs`;
  await demoPage.route(historyRoute, async (route) => {
    const response = await route.fetch();
    await route.fulfill({ response, json: { ...await response.json(), storage_exhausted: true } });
  });
  await refreshDemos.click();
  await demoPage.getByText("Demo runs are paused. Free space where OOUU saves runs, then refresh runs.").waitFor();
  await demoPage.unroute(historyRoute);
  await viewDemo(1);
  await demoPage.getByRole("heading", { name: "Compare repair quotes" }).waitFor();
  await demoPage.getByText("Unspecified", { exact: true }).waitFor();
  await demoPage.locator("#demo-report").getByText("Source details", { exact: true }).click();
  const firstSource = demoPage.getByText(/^repair-quotes\.txt · [a-f0-9]{64}$/);
  await firstSource.waitFor();
  const originalDigest = await firstSource.textContent();
  assert.equal(await demoPage.locator("#runs > li").count(), 1);
  const choices = await demoPage.locator("#demo-choice > option").evaluateAll(
    (options) => options.map((option) => ({ id: option.value, title: option.textContent })),
  );
  assert.equal(choices.length, 7);
  for (const [index, choice] of choices.slice(1).entries()) {
    const id = index + 2;
    await startExample(choice.id);
    await demoPage.getByText(`Run ${id} accepted. Refresh runs to see its status.`).waitFor();
    await viewDemo(id);
    await demoPage.getByRole("heading", { name: choice.title }).waitFor();
  }
  assert.equal(await demoPage.locator("#runs > li").count(), 7);

  const interruptId = choices.length + 1;
  const retryId = interruptId + 1;
  const journalSql = (statement) => execFileSync(python, [
    "-B", "-c",
    "import sqlite3, sys\nwith sqlite3.connect(sys.argv[1]) as journal:\n    journal.executescript(sys.argv[2])",
    join(stateDirectory, "runs.sqlite3"), statement,
  ], { timeout: 5000, stdio: "ignore" });
  journalSql(`CREATE TRIGGER expire_demo AFTER INSERT ON run_leases WHEN NEW.run_id = ${interruptId}
              BEGIN UPDATE run_leases SET expires_at_ms = 0 WHERE generation = NEW.generation; END;`);
  await startExample("repair-quotes");
  await demoPage.getByText(`Run ${interruptId} accepted. Refresh runs to see its status.`).waitFor();
  const retryButton = await waitForAction(`Retry for run ${interruptId}`);
  journalSql("DROP TRIGGER expire_demo;");
  const retryRoute = `${demo.origin}/api/runs/${interruptId}/retry`;
  await demoPage.route(retryRoute, async (route) => {
    const accepted = await route.fetch();
    assert.equal(accepted.status(), 202);
    assert.deepEqual(await accepted.json(), { id: String(retryId) });
    await route.abort();
  });
  await retryButton.click();
  await demoPage.getByText("Could not confirm the retry. Try again or refresh runs.").waitFor();
  await demoPage.unroute(retryRoute);
  await retryButton.click();
  await demoPage.getByText(`Run ${retryId} accepted. Refresh runs to see its status.`).waitFor();
  assert.equal(await retryButton.count(), 0);
  assert.equal(await demoPage.locator("#runs > li").count(), retryId);
  const lineage = `repair-quotes · Retry of run ${interruptId}`;
  await demoPage.getByText(lineage, { exact: true }).waitFor();
  await viewDemo(retryId);
  await demoPage.getByRole("heading", { name: "Compare repair quotes" }).waitFor();
  assert.deepEqual((await new AxeBuilder({ page: demoPage }).include("#runs").analyze()).violations, []);
  await tab("Workflows").click();
  await demoPage.getByRole("heading", { name: "Workflows", exact: true }).waitFor();
  assert.equal(await tab("Workflows").getAttribute("aria-current"), "page");
  await demoPage.goBack();
  await demoPage.getByRole("heading", { name: "Activity", exact: true }).waitFor();
  await demoPage.goForward();
  await demoPage.locator("#workflow-status").getByText("The workflow is ready.").waitFor();
  await demoPage.getByLabel("Bundled workflow").selectOption({ label: "Group positive sales" });
  const totalsInput = demoPage.getByRole("combobox", { name: /^rows for totals/ });
  await totalsInput.waitFor();
  const output = demoPage.getByRole("button", { name: "Select output from all-sales", exact: true });
  const inputPort = demoPage.getByRole("button", { name: "Connect rows for totals", exact: true });
  await output.press("Enter");
  assert.equal(await output.getAttribute("aria-pressed"), "true");
  assert.equal(await inputPort.isEnabled(), true);
  assert.equal(await demoPage.getByRole("button", { name: "Connect Source for report", exact: true }).isDisabled(), true);
  await output.press("Escape");
  assert.equal(await inputPort.isDisabled(), true);
  await output.click();
  await inputPort.press("Enter");
  assert.equal(await totalsInput.inputValue(), "all-sales.rows");
  assert.equal(await totalsInput.evaluate((input) => document.activeElement === input), true);
  await demoPage.waitForFunction(() => {
    const canvas = document.getElementById("workflow-lines");
    const context = canvas.getContext("2d");
    return context.getImageData(0, 0, canvas.width, canvas.height).data.some((byte) => byte > 0);
  });
  await totalsInput.selectOption("positive.rows");
  await totalsInput.selectOption("all-sales.rows");
  await demoPage.setViewportSize({ width: 375, height: 720 });
  assert.equal(await demoPage.locator("#workflow-lines").isVisible(), false);
  assert.equal(await totalsInput.inputValue(), "all-sales.rows");
  assert.ok(await demoPage.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  assert.deepEqual((await new AxeBuilder({ page: demoPage }).include("#workflow-editor").analyze()).violations, []);
  await demoPage.setViewportSize({ width: 1280, height: 720 });
  await demoPage.getByRole("button", { name: "Check workflow" }).click();
  await demoPage.getByText("Edit script", { exact: true }).click();
  const script = demoPage.getByLabel("Workflow script");
  const [exported] = await Promise.all([demoPage.waitForEvent("download"),
    demoPage.getByRole("button", { name: "Download script" }).click()]);
  assert.equal(exported.suggestedFilename(), "positive-sales.oouu");
  const source = await script.inputValue();
  assert.match(source, /step totals = sales\.group-currency\(rows: all-sales\.rows\)/);
  const instructions = source.split("\n").filter((line) => line.startsWith("step "));
  const reversed = source.replace(/^step .+$/gm, () => instructions.pop());
  await script.fill(reversed);
  await demoPage.getByRole("button", { name: "Read script" }).click();
  await demoPage.locator("#workflow-status").getByText("The workflow is ready.").waitFor();
  const steps = demoPage.locator("#workflow-steps > li > small");
  await steps.nth(1).filter({ hasText: /^totals ·/ }).waitFor();
  assert.deepEqual((await steps.allTextContents()).map((label) => label.split(" · ")[0]),
    ["all-sales", "totals", "positive"]);
  const chained = [
    "oouu 1", "workflow review-flow", "input orders: csv", "step all-sales = sales.read(file: orders)",
    "step positive = sales.filter-positive(rows: all-sales.rows)",
    "step cleaned = sales.filter-positive(rows: positive.rows)", "step totals = sales.group-currency(rows: cleaned.rows)",
    "output report = totals.text",
  ].join("\n");
  await script.fill(chained);
  await demoPage.getByRole("button", { name: "Read script" }).click();
  const cleaned = demoPage.getByRole("combobox", { name: /^rows for cleaned/ });
  await cleaned.waitFor();
  await demoPage.getByRole("combobox", { name: /^rows for positive/ }).selectOption("cleaned.rows");
  await demoPage.getByRole("button", { name: "Check workflow" }).click();
  await demoPage.locator("#workflow-status").getByText("A connection loops back to an earlier step.", { exact: true }).waitFor();
  const positive = demoPage.locator("#workflow-steps > li").filter({
    has: demoPage.getByText(/^positive · rows \(rows\)$/),
  });
  await positive.getByRole("button", { name: /^Remove / }).click();
  assert.equal(await cleaned.inputValue(), "");
  await script.fill("oouu 2");
  await demoPage.getByRole("button", { name: "Read script" }).click();
  await demoPage.getByText("Start the script with oouu 1.", { exact: true }).waitFor();
  await demoPage.getByLabel("Open .oouu file").setInputFiles({
    name: "example.oouu", mimeType: "text/plain", buffer: Buffer.from(source),
  });
  await demoPage.locator("#workflow-status").getByText("The workflow is ready.").waitFor();
  await demoPage.getByRole("button", { name: "New workflow" }).click();
  await demoPage.getByRole("button", { name: "Select output from file", exact: true }).click();
  await demoPage.getByText("This workflow has no compatible inputs for that output.", { exact: true }).waitFor();
  await demoPage.getByRole("button", { name: "Add file input" }).click();
  await demoPage.getByRole("button", { name: "Remove file-1" }).click();
  await demoPage.getByLabel("Step", { exact: true }).selectOption("sales.summarize");
  await demoPage.getByRole("button", { name: "Add step" }).click();
  await demoPage.getByRole("button", { name: "Add result" }).click();
  await tab("Tasks").click();
  await demoPage.getByRole("button", { name: "Browse templates", exact: true }).click();
  const starters = demoPage.locator("#task-list");
  await starters.getByRole("listitem").filter({ hasText: "Sales report and email draft" }).getByRole("button", { name: "Use template" }).click();
  await demoPage.getByText("Task added.", { exact: true }).waitFor();
  await demoPage.getByLabel("Find by name or tag").fill("Sales");
  await starters.getByText("More actions", { exact: true }).click();
  await starters.getByRole("button", { name: "Make a copy" }).click();
  await demoPage.getByText("Copy added.", { exact: true }).waitFor();
  const copy = starters.getByRole("listitem").filter({ hasText: "Copy of Sales report and email draft" });
  await copy.getByText("More actions", { exact: true }).click();
  await copy.getByRole("button", { name: "Save as template" }).click();
  await demoPage.getByText("Template saved.", { exact: true }).waitFor();
  await demoPage.getByRole("button", { name: "My tasks", exact: true }).click();
  await copy.getByRole("button", { name: "Edit", exact: true }).click();
  await demoPage.getByLabel("Tags separated by commas").fill("Sales, Weekly");
  await demoPage.getByRole("button", { name: "Save task", exact: true }).click();
  await demoPage.getByText("Task saved.", { exact: true }).waitFor();
  await demoPage.getByLabel("Find by name or tag").fill("Weekly");
  assert.equal(await starters.locator(":scope > li").count(), 1);
  assert.equal(await copy.getByRole("list", { name: "Tags" }).getByText("Weekly").textContent(), "Weekly");
  await copy.getByRole("button", { name: "Run now", exact: true }).click();
  const activity = demoPage.locator("#task-activity");
  await demoPage.getByRole("heading", { name: "Activity", exact: true }).waitFor();
  await tab("Tasks").click();
  await copy.getByRole("button", { name: "Choose a file" }).click();
  const sourceFile = activity.getByLabel("File for orders");
  await sourceFile.setInputFiles(join(root, "examples/sales-previous.fixture.csv"));
  await tab("Tasks").click();
  await Promise.all([
    demoPage.waitForResponse((response) => response.url() === demo.origin + "/api/activity"),
    tab("Activity").click(),
  ]);
  assert.equal(await sourceFile.evaluate((input) => input.files[0]?.name), "sales-previous.fixture.csv");
  await activity.getByText("Reuse this file in future runs").click();
  await activity.getByRole("button", { name: "Use this file" }).click();
  await activity.getByText("The results are ready to open or download.", { exact: false }).waitFor();
  await tab("Tasks").click();
  await copy.getByRole("button", { name: "Choose a file" }).waitFor({ state: "hidden" });
  await tab("Activity").click();
  await activity.getByText("Review email draft", { exact: true }).click();
  await activity.getByText("Total: MXN 3.50", { exact: false }).filter({ visible: true }).waitFor();
  const [log] = await Promise.all([demoPage.waitForEvent("download"),
    activity.getByRole("button", { name: "Download activity" }).click()]);
  assert.equal(log.suggestedFilename(), "task-activity.txt");
  await demoPage.getByLabel("Find a run").fill("unmatched synthetic search");
  await activity.getByText("No runs match your search.", { exact: true }).waitFor();
  await demoPage.getByLabel("Find a run").fill("Weekly");
  assert.equal(await activity.locator("#task-activity-list > li").count(), 1);
  await activity.getByText("Files used", { exact: true }).click();
  await activity.getByText("sales-previous.fixture.csv", { exact: true }).waitFor();
  await tab("Tasks").click();
  await copy.getByRole("button", { name: "Repeat", exact: true }).click();
  const schedule = demoPage.getByRole("dialog");
  await schedule.getByLabel("Repeat every").waitFor();
  await demoPage.keyboard.press("Escape");
  await schedule.waitFor({ state: "hidden" });
  const repeat = copy.getByRole("button", { name: "Repeat", exact: true });
  assert.equal(await repeat.evaluate((button) => button === document.activeElement), true);
  await repeat.click();
  await schedule.getByLabel("Repeat every").selectOption("monthly");
  await schedule.getByLabel("Day of the month").fill("31");
  await schedule.getByLabel("Time zone").fill("UTC");
  await schedule.getByRole("button", { name: "Preview dates" }).click();
  await schedule.locator("#schedule-next > li").nth(2).waitFor();
  await schedule.getByRole("button", { name: "Save repeat" }).click();
  await schedule.getByText("Repeat saved.", { exact: true }).waitFor();
  await schedule.getByRole("button", { name: "Pause repeat" }).click();
  await schedule.getByText("Repeats are paused.", { exact: true }).waitFor();
  await schedule.getByRole("button", { name: "Resume repeat" }).click();
  await schedule.getByText("Next run", { exact: true }).waitFor();
  await schedule.getByRole("button", { name: "Close repeat settings" }).click();
  await copy.locator("time").waitFor();
  await tab("Activity").click();
  await activity.getByRole("button", { name: "Make a copy", exact: true }).click();
  await activity.getByText("Task copied from this run.", { exact: true }).waitFor();
  await tab("Tasks").click();
  await starters.getByRole("button", { name: "Open original run", exact: true }).click();
  await activity.locator("#task-activity-status").filter({ hasText: "Ready to review" }).waitFor();
  await tab("Workflows").click();
  const workflowName = demoPage.getByLabel("Workflow name", { exact: true });
  const validation = demo.origin + "/api/workflows/validate";
  const pendingCheck = Promise.withResolvers();
  const hold = async (request) => {
    await pendingCheck.promise;
    await request.continue();
  };
  await demoPage.route(validation, hold, { times: 1 });
  try {
    await Promise.all([
      demoPage.waitForRequest(validation),
      demoPage.getByRole("button", { name: "Check workflow", exact: true }).click(),
    ]);
    await workflowName.fill("recent-workflow");
    pendingCheck.resolve();
    await demoPage.getByText("Your workflow changed during the check. Check it again.", { exact: true }).waitFor();
    assert.equal(await workflowName.inputValue(), "recent-workflow");
  } finally {
    pendingCheck.resolve();
    await demoPage.unroute(validation, hold);
  }
  const saveEntry = demoPage.getByRole("button", { name: "Save as a task", exact: true });
  const taskDetails = demoPage.getByRole("form", { name: "Task details" });
  await saveEntry.click();
  await taskDetails.getByRole("button", { name: "Cancel", exact: true }).click();
  assert.equal(await saveEntry.evaluate((button) => document.activeElement === button), true);
  assert.equal(await workflowName.inputValue(), "recent-workflow");
  await saveEntry.click();
  await taskDetails.getByLabel("Task name", { exact: true }).fill("Custom workflow");
  await taskDetails.getByLabel("Tags separated by commas").fill("Custom");
  await taskDetails.getByRole("button", { name: "Save task", exact: true }).click();
  await demoPage.getByLabel("Find by name or tag").fill("Custom");
  await starters.getByRole("heading", { name: "Custom workflow", exact: true }).waitFor();
  await demoPage.getByLabel("Find by name or tag").fill("");
  await demoPage.getByRole("button", { name: "Templates", exact: true }).click();
  const spending = starters.getByRole("listitem").filter({ hasText: "Check my spending" });
  await spending.getByRole("button", { name: "Use template" }).click();
  const statement = { name: "test-statement.csv", mimeType: "text/csv",
    buffer: Buffer.from("Memo,Value,Posted\nShop,25.85,12/3/2026\nRefund,-5.50,12/4/2026\n") };
  await demoPage.getByLabel("Choose a CSV for spending columns").setInputFiles(statement);
  await demoPage.getByText("Choose the date, description, and amount columns.", { exact: true }).waitFor();
  const dateColumn = demoPage.getByRole("combobox", { name: /^Date column/ });
  await dateColumn.selectOption("Posted");
  await demoPage.getByLabel("Description column").selectOption("Memo");
  await demoPage.getByLabel("Amount column").selectOption("Value");
  await demoPage.getByLabel("Currency used by the file").selectOption("USD");
  await demoPage.getByLabel("Date format").selectOption("month-first");
  await demoPage.getByLabel("Money spent appears as").selectOption("positive");
  await taskDetails.getByRole("button", { name: "Save task", exact: true }).click();
  await spending.getByRole("button", { name: "Run now", exact: true }).click();
  await tab("Today").click();
  const waitingForStatement = demoPage.locator("#today-waiting > li").filter({ hasText: "Check my spending" });
  await waitingForStatement.getByRole("button", { name: "Choose a file" }).click();
  await activity.getByLabel("File for statement").setInputFiles(statement);
  await activity.getByRole("button", { name: "Use this file" }).click();
  await activity.getByText("Review spending-report", { exact: true }).click();
  await activity.getByText(/Money out 25\.85  Money in 5\.50  Net out 20\.35/).waitFor();
  await tab("Today").click();
  const reviewSpending = demoPage.locator("#today-review > li").filter({ hasText: "Check my spending" });
  await demoPage.locator("#today-upcoming").getByText("Copy of Sales report and email draft", { exact: true }).waitFor();
  await reviewSpending.getByRole("button", { name: "Open source" }).click();
  await activity.getByText("Review spending-report", { exact: true }).waitFor();
  await tab("Today").click();
  await reviewSpending.getByRole("button", { name: "Correct", exact: true }).click();
  assert.equal(await dateColumn.inputValue(), "Posted");
  await tab("Today").click();
  await reviewSpending.getByRole("button", { name: "Mark done" }).click();
  await demoPage.getByText("Marked as reviewed.", { exact: true }).waitFor();
  await reviewSpending.waitFor({ state: "detached" });
  await tab("Tasks").click();
  await spending.getByRole("button", { name: "Run now", exact: true }).click();
  const recentStatement = { ...statement, buffer: Buffer.from(
    "Memo,Value,Posted\nShop,31.85,12/3/2026\nRefund,-5.50,12/4/2026\n") };
  await activity.getByLabel("File for statement").setInputFiles(recentStatement);
  await activity.getByRole("button", { name: "Use this file" }).click();
  await activity.getByText("What changed", { exact: true }).click();
  await activity.getByText(/Money out 25\.85.+→ Money out 31\.85/).waitFor();
  await activity.getByRole("button", { name: "Open previous run", exact: true }).click();
  await activity.getByText("You marked this run as reviewed.", { exact: true }).waitFor();
  await tab("Tasks").click();
  await demoPage.getByRole("button", { name: "Templates", exact: true }).click();
  const family = starters.getByRole("listitem").filter({ hasText: "Plan the family week" });
  await family.getByRole("button", { name: "Use template" }).click();
  await family.getByRole("button", { name: "Run now", exact: true }).click();
  const notes = activity.getByLabel("Paste notes");
  await notes.fill("2026-12-11 | Return the school form");
  await activity.getByLabel("File for calendar").setInputFiles(join(root, "examples/family-calendar.fixture.ics"));
  await activity.locator("fieldset").filter({ hasText: "File for calendar" })
    .getByRole("button", { name: "Use this file" }).click();
  await activity.getByLabel("File for calendar").waitFor({ state: "detached" });
  assert.equal(await notes.inputValue(), "2026-12-11 | Return the school form");
  await activity.getByRole("button", { name: "Use this file" }).click();
  await activity.getByText("Review family-checklist", { exact: true }).click();
  await activity.getByText(/Soccer practice overlaps with Pick up library books/).waitFor();
  await tab("Today").click();
  await demoPage.getByRole("button", { name: "Try a spending example" }).click();
  await demoPage.getByText(`Run ${retryId + 1} accepted. Refresh runs to see its status.`).waitFor();
  await viewDemo(retryId + 1);
  await demoPage.getByRole("heading", { name: "Review monthly spending", exact: true }).waitFor();
  await tab("Today").click();
  const schoolForm = demoPage.locator("#today-dates > li").filter({ hasText: "Return the school form" });
  await schoolForm.getByRole("button", { name: "Open source" }).click();
  await activity.getByText("Review family-checklist", { exact: true }).waitFor();
  await tab("Today").click();
  await schoolForm.getByRole("button", { name: "Mark done" }).click();
  await schoolForm.waitFor({ state: "detached" });
  await demoPage.setViewportSize({ width: 375, height: 720 });
  assert.ok(await demoPage.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  assert.deepEqual((await new AxeBuilder({ page: demoPage }).include("#today").analyze()).violations, []);
  await collectApplicationCoverage(demoPage, demo.origin, report);
  await demo.stop();
  const restored = execFileSync(fixture, ["copy-state", stateDirectory, directory], {
    cwd: root, encoding: "utf8", timeout: 10_000,
  }).trimEnd();
  const restarted = await demoLauncher(t, python, restored);
  const reopened = await context.newPage();
  reopened.setDefaultTimeout(5000);
  await reopened.goto(restarted.origin + "/#activity");
  const newCode = reopened.getByLabel("Pairing code");
  await newCode.fill(restarted.code);
  await newCode.press("Enter");
  await reopened.getByRole("button", { name: `View preview for run ${retryId}` }).click();
  await reopened.getByText(lineage, { exact: true }).waitFor();
  assert.equal(await reopened.locator("#runs > li").count(), retryId + 1);
  await reopened.getByRole("heading", { name: "Compare repair quotes" }).waitFor();
  await reopened.locator("#demo-report").getByText("Source details", { exact: true }).click();
  await reopened.getByText(originalDigest, { exact: true }).waitFor();

  await exerciseImports(t, context, directory, report);
  await exerciseSetup(t, context, directory, python, report);

  // The pure protocol parser has its own unit coverage gate.
  const { lines: lineSummary, branches } = report.getCoverageSummary().data;
  for (const [metric, summary] of [["line", lineSummary], ["branch", branches]]) {
    console.log(`Browser application ${metric} coverage: ${summary.pct}%`);
    assert.ok(summary.total > 0 && summary.covered / summary.total >= 0.9);
  }
  const downloads = report.fileCoverageFor(join(dist, "model_downloads.js")).toSummary().data;
  for (const metric of ["lines", "branches"]) {
    console.log(`Model download UI ${metric} coverage: ${downloads[metric].pct}%`);
    assert.ok(downloads[metric].total > 0 && downloads[metric].covered / downloads[metric].total >= 0.9);
  }
}

test("Chromium pairs, reviews, cancels and safely recovers from errors", { timeout: 45_000 }, async (t) => {
  const python = process.env.OOUU_TEST_PYTHON;
  assert.ok(python, "set OOUU_TEST_PYTHON to the fixture worker interpreter path");
  const directory = mkdtempSync(join(tmpdir(), "oouu-ui-"));
  t.after(() => rmSync(directory, { recursive: true, force: true }));
  await t.test("workflows and recovery", (session) => exerciseBrowser(session, directory, python));
});
