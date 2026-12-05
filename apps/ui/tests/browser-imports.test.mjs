import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash, randomUUID } from "node:crypto";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, unlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { chromium } from "playwright";
import { demoLauncher, downloadSalesDraft, downloadSalesReport, previewLauncher, readPreviewSession,
  root, start } from "./browser-preview.mjs";

const crashFixture = ["-B", "-m", "apps.ui.tests.import_crash_fixture"];
const csv = join(root, "examples", "sales-previous.fixture.csv");
const mappedCsv = join(root, "examples", "sales-mapped.fixture.csv");
const mappedHeadings = ["folio_pedido", "codigo_moneda", "importe_venta"];

function crashFixtureCommand(python, args, timeout) {
  return execFileSync(python, [...crashFixture, ...args], { cwd: root, encoding: "utf8", timeout }).trim();
}

async function waitFor(description, condition, milliseconds, interval = 100) {
  const deadline = performance.now() + milliseconds;
  while (!(await condition())) {
    assert.ok(performance.now() < deadline, description);
    await delay(interval);
  }
}

async function interruptImport(t, python, state, checkpoint) {
  const { child, exited } = start(t, python, [...crashFixture, "pause", state, checkpoint], "SIGINT");
  const { origin, code } = await readPreviewSession(child, true);
  const session = await fetch(`${origin}/api/session`, {
    method: "POST", headers: { Origin: origin, Authorization: `Bearer ${code}` },
  });
  assert.equal(session.status, 200);
  const { token } = await session.json();
  const key = randomUUID().replaceAll("-", "");
  const upload = await fetch(`${origin}/api/sales-import/csv`, {
    method: "POST",
    headers: {
      Origin: origin, Authorization: `Bearer ${token}`, "Content-Type": "application/octet-stream",
      "Idempotency-Key": key,
    },
    body: readFileSync(csv),
  });
  assert.equal(upload.status, 202);
  assert.equal((await upload.json()).id, key);
  await waitFor("Docker worker did not reach the crash checkpoint", async () => {
    if (existsSync(checkpoint)) return true;
    const receipt = await fetch(`${origin}/api/sales-import/${key}`, {
      headers: { Authorization: `Bearer ${token}` }, signal: AbortSignal.timeout(5000),
    });
    assert.equal(receipt.status, 200);
    const { status } = await receipt.json();
    assert.equal(status, "running", `Import reached ${status} before the crash checkpoint`);
    return false;
  }, 220_000, 1000);
  const worker = readFileSync(checkpoint, "ascii");
  assert.match(worker, /^[a-f0-9]{64}$/);
  assert.ok(child.kill("SIGKILL"));
  assert.deepEqual(await exited, [null, "SIGKILL"]);
  await waitFor("The killed launcher left the loopback service running", async () => {
    try {
      await fetch(`${origin}/health`, { signal: AbortSignal.timeout(1000) });
      return false;
    } catch (error) {
      if (error.cause?.code === "ECONNREFUSED") return true;
      if (error.cause?.code === "ECONNRESET" || error.cause?.code === "UND_ERR_SOCKET") return false;
      throw error;
    }
  }, 8000);
  assert.equal(crashFixtureCommand(python, ["container", worker], 10_000), "present");
  return worker;
}

async function summarize(page, source) {
  await page.getByLabel("Sales spreadsheet").setInputFiles(source);
  await page.getByRole("button", { name: "Summarize file" }).click();
  await page.getByText("Upload accepted. Check import to see the result.", { exact: true }).waitFor();
  const check = page.getByRole("button", { name: "Check import" });
  const deadline = performance.now() + 425_000;
  while (await check.isVisible()) {
    assert.ok(performance.now() < deadline, "The isolated worker exceeded the import deadline");
    await check.click();
    await page.locator("#import-controls:enabled").waitFor();
    if (await check.isVisible()) await delay(1000);
  }
  return page.locator("#import-status").textContent();
}

test("Chromium shares memory reservations and recovers an abandoned import", { timeout: 2_000_000 }, async (t) => {
  const python = process.env.OOUU_TEST_PYTHON;
  assert.ok(python, "set OOUU_TEST_PYTHON to the launcher interpreter path");
  const directory = mkdtempSync(join(tmpdir(), "oouu-browser-import-check-"));
  const state = join(directory, "preview journal, with spaces");
  const competingState = join(directory, "competing preview");
  try {
    await checkRecoveredImports(t, python, directory, state, competingState);
  } finally {
    t.after(() => {
      for (const folder of [state, competingState]) {
        if (existsSync(folder)) crashFixtureCommand(python, ["cleanup", folder], 100_000);
      }
      rmSync(directory, { recursive: true, force: true });
    });
  }
});

async function pair(browser, preview, foreign) {
  const page = await browser.newPage();
  page.setDefaultTimeout(8000);
  await page.route("**/*", (route) => {
    const origin = new URL(route.request().url()).origin;
    if (origin === preview.origin) return route.continue();
    foreign.add(origin);
    return route.abort();
  });
  await page.goto(preview.origin + "/#tasks");
  const pairing = page.getByLabel("Pairing code");
  await pairing.fill(preview.code);
  await pairing.press("Enter");
  return page;
}

async function assertSummary(page, total, digest, headings) {
  await page.getByText("Sales summary verified.", { exact: true }).waitFor();
  assert.equal(await page.locator("#import-total").textContent(), `MXN ${total}`);
  assert.equal(await page.locator("#import-rows").textContent(), "2");
  assert.equal(await page.locator("#import-digest").textContent(), digest);
  const columns = page.locator("#import-columns");
  assert.equal(await columns.isVisible(), false);
  await page.locator("#import-evidence > summary").click();
  assert.equal(await columns.isVisible(), headings !== undefined);
  if (headings) assert.deepEqual(await columns.locator("dd").allTextContents(), headings);
}

async function checkRecoveredImports(t, python, directory, state, competingState) {
  const xlsx = join(directory, "sales-values.xlsx");
  const cached = join(directory, "sales-cached-formula.xlsx");
  for (const [path, options] of [[xlsx, []], [cached, ["--cached-formula"]]]) {
    const workbook = execFileSync(python, ["-B", "-m", "scripts.sales_xlsx_fixture", ...options], {
      cwd: root, timeout: 5000,
    });
    writeFileSync(path, workbook, { mode: 0o600, flag: "wx" });
  }

  const abandoned = await interruptImport(t, python, state, join(directory, "worker-id"));
  const browser = await chromium.launch();
  t.after(() => browser.close());
  const foreign = new Set();
  const contender = await previewLauncher(t, python, [...crashFixture, "one-worker-headroom", competingState]);
  const competing = await pair(browser, contender, foreign);
  const refusal = "Not enough memory to start the import. Free memory and select the spreadsheet again.";
  assert.equal(await summarize(competing, csv), refusal);
  assert.equal(await competing.locator("#import-summary").isVisible(), false);
  assert.equal(crashFixtureCommand(python, ["container", abandoned], 10_000), "present");
  await competing.reload();
  await competing.getByText(refusal, { exact: true }).waitFor();
  assert.equal(await competing.getByRole("button", { name: "Summarize file" }).isEnabled(), true);

  const modelDirectory = join(directory, "models");
  const preview = await demoLauncher(t, python, state, ["--setup", "--imports", "--model-directory", modelDirectory]);
  assert.equal(crashFixtureCommand(python, ["container", abandoned], 10_000), "absent");
  assert.equal(await summarize(competing, csv), "Sales summary verified.");
  await assertSummary(competing, "3.50", createHash("sha256").update(readFileSync(csv)).digest("hex"));
  await contender.stop();
  t.diagnostic("A competing launcher admitted the import after recovery released the abandoned worker's reservation");

  const recovered = await pair(browser, preview, foreign);
  await recovered.getByRole("link", { name: "Settings", exact: true }).click();
  await recovered.getByRole("heading", { name: "Model recommendation" }).waitFor();
  await recovered.getByRole("button", { name: "Download for qwen2.5-0.5b-instruct-q4-k-m" }).waitFor();
  assert.equal(await recovered.locator("#setup-next").isVisible(), false);
  assert.deepEqual(readdirSync(modelDirectory), []);
  await recovered.getByRole("link", { name: "Tasks", exact: true }).click();
  await recovered.getByLabel("Sales spreadsheet").waitFor();
  const status = recovered.locator("#import-status");
  await status.filter({ hasText: /\S/ }).waitFor();
  assert.equal(await status.textContent(), "Import interrupted. Select the spreadsheet again to start a new import.");
  assert.equal(await recovered.locator("#import-summary").isVisible(), false);

  const selected = join(directory, "selected.csv");
  const contents = readFileSync(mappedCsv);
  writeFileSync(selected, contents, { mode: 0o600, flag: "wx" });
  const digest = createHash("sha256").update(contents).digest("hex");
  assert.equal(await summarize(recovered, selected), "Sales summary verified.");
  await assertSummary(recovered, "0.09", digest, mappedHeadings);
  const report = await downloadSalesReport(recovered);
  assert.equal(report, [
    "Sales summary", "", "Total: MXN 0.09", "Rows: 2", `Source SHA-256: ${digest}`,
    "CSV lines: 2-3", "Contract: synthetic-sales-csv-v2", "Order ID column: folio_pedido",
    "Currency column: codigo_moneda", "Sale amount column: importe_venta", "",
  ].join("\n"));
  const draft = await downloadSalesDraft(recovered);
  assert.equal(draft, `Subject: Sales summary\n\n${report}`);
  await preview.stop();
  unlinkSync(selected);

  const restarted = await demoLauncher(t, python, state, ["--imports"]);
  const page = await pair(browser, restarted, foreign);
  await assertSummary(page, "0.09", digest, mappedHeadings);
  assert.equal(await page.getByLabel("Sales spreadsheet").inputValue(), "");
  assert.equal(await downloadSalesReport(page), report);
  assert.equal(await downloadSalesDraft(page), draft);
  t.diagnostic("Downloaded the same verified CSV report and email draft before and after restart");
  assert.equal(await summarize(page, xlsx), "Sales summary verified.");
  await assertSummary(page, "0.09", createHash("sha256").update(readFileSync(xlsx)).digest("hex"));
  const workbookReport = await downloadSalesReport(page);
  assert.match(workbookReport, /\nWorksheet: Sales\nWorksheet rows: 2-3\nContract: synthetic-sales-xlsx-v1\n/);
  assert.equal(await downloadSalesDraft(page), `Subject: Sales summary\n\n${workbookReport}`);
  const ambiguous = {
    name: "ambiguous.csv", mimeType: "text/csv", buffer: Buffer.from("folio_pedido,order_id,moneda\na,b,MXN\n"),
  };
  for (const unsupported of [cached, ambiguous]) {
    assert.equal(await summarize(page, unsupported), "Could not verify a summary. Check the spreadsheet format and values.");
    assert.equal(await page.locator("#import-summary").isVisible(), false);
    assert.equal(await page.locator("#download-import-report").getAttribute("href"), null);
    assert.equal(await page.locator("#download-import-draft").getAttribute("href"), null);
  }
  assert.equal(await page.locator("#runs > li").count(), 0);
  assert.deepEqual([...foreign], []);
  await restarted.stop();
  assert.deepEqual(readdirSync(state).sort(), ["import-worker", "runs.sqlite3", "runs.sqlite3.lock", "task-inputs"]);
  assert.deepEqual(readdirSync(join(state, "task-inputs")), []);
  const [scope] = readdirSync(join(state, "import-worker"));
  assert.deepEqual(readdirSync(join(state, "import-worker", scope)), []);
}
