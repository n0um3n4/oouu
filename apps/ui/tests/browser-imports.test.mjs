import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { chromium } from "playwright";
import { demoLauncher, root } from "./browser-preview.mjs";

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

test("Chromium imports selected spreadsheets through the offline Docker worker", { timeout: 1_600_000 }, async (t) => {
  const python = process.env.OOUU_TEST_PYTHON;
  assert.ok(python, "set OOUU_TEST_PYTHON to the launcher interpreter path");
  const directory = mkdtempSync(join(tmpdir(), "oouu-browser-import-check-"));
  t.after(() => rmSync(directory, { recursive: true, force: true }));
  const xlsx = join(directory, "sales-values.xlsx");
  const cached = join(directory, "sales-cached-formula.xlsx");
  for (const [path, options] of [[xlsx, []], [cached, ["--cached-formula"]]]) {
    const workbook = execFileSync(python, ["-B", "-m", "scripts.sales_xlsx_fixture", ...options], {
      cwd: root, timeout: 5000,
    });
    writeFileSync(path, workbook, { mode: 0o600, flag: "wx" });
  }

  const state = join(directory, "preview journal, with spaces");
  const preview = await demoLauncher(t, python, state, ["--imports"]);
  const browser = await chromium.launch();
  t.after(() => browser.close());
  const page = await browser.newPage();
  page.setDefaultTimeout(8000);
  const foreign = new Set();
  await page.route("**/*", (route) => {
    const origin = new URL(route.request().url()).origin;
    if (origin === preview.origin) return route.continue();
    foreign.add(origin);
    return route.abort();
  });
  await page.goto(preview.origin);
  const pairing = page.getByLabel("Pairing code");
  await pairing.fill(preview.code);
  await pairing.press("Enter");

  const csv = join(root, "examples", "sales-previous.fixture.csv");
  for (const [source, total] of [[csv, "3.50"], [xlsx, "0.09"]]) {
    assert.equal(await summarize(page, source), "Sales summary verified.");
    assert.equal(await page.locator("#import-total").textContent(), `MXN ${total}`);
    assert.equal(await page.locator("#import-rows").textContent(), "2");
    const digest = createHash("sha256").update(readFileSync(source)).digest("hex");
    assert.equal(await page.locator("#import-digest").textContent(), digest);
    t.diagnostic(`Verified MXN ${total} and the selected file digest`);
  }
  assert.equal(await summarize(page, cached), "Could not verify a summary. Check the spreadsheet format and values.");
  assert.equal(await page.locator("#import-summary").isVisible(), false);
  assert.equal(await page.locator("#runs > li").count(), 0);
  assert.deepEqual([...foreign], []);
  await preview.stop();
  assert.deepEqual(readdirSync(state).sort(), ["import-worker", "runs.sqlite3", "runs.sqlite3.lock"]);
  const [scope] = readdirSync(join(state, "import-worker"));
  assert.deepEqual(readdirSync(join(state, "import-worker", scope)), []);
});
