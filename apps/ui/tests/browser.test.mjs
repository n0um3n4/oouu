import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { createConnection } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import AxeBuilder from "@axe-core/playwright";
import coverage from "istanbul-lib-coverage";
import { chromium } from "playwright";
import v8ToIstanbul from "v8-to-istanbul";

const root = fileURLToPath(new URL("../../../", import.meta.url));
const dist = join(root, "apps", "ui", "dist");
const fixture = join(root, "target", "debug", "sales_fixture");
const api = join(root, "target", "debug", "oouu-api");

function start(t, file, args) {
  const child = spawn(file, args, { cwd: root, stdio: ["ignore", "pipe", "inherit"] });
  const exited = once(child, "exit");
  t.after(async () => {
    if (child.exitCode === null && child.signalCode === null) {
      child.kill();
    }
    await exited;
  });
  return { child, exited };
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
  const entry = entries.find(({ url }) => url === `${origin}/app.js`);
  assert.ok(entry?.source, "Chromium did not report the application script");
  const converter = v8ToIstanbul(join(dist, "app.js"), 0, { source: entry.source });
  await converter.load();
  converter.applyCoverage(entry.functions);
  report.merge(converter.toIstanbul());
}

test("Chromium pairs, reviews, cancels and safely recovers from errors", { timeout: 45_000 }, async (t) => {
  const python = process.env.OOUU_TEST_PYTHON;
  assert.ok(python, "set OOUU_TEST_PYTHON to the fixture worker interpreter path");
  const directory = mkdtempSync(join(tmpdir(), "oouu-ui-"));
  t.after(() => rmSync(directory, { recursive: true, force: true }));
  execFileSync(fixture, [python, directory], { cwd: root, stdio: "ignore", timeout: 10_000 });
  const { child } = start(t, api, ["0", directory, dist]);
  const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
  const origin = (await lines.next()).value;
  assert.match(origin, /^http:\/\/127\.0\.0\.1:[0-9]+$/);
  const code = (await lines.next()).value?.slice("Pairing code ".length);
  assert.equal(code?.length, 43);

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
  await axe();
  await input.fill("B".repeat(43));
  await input.press("Enter");
  await message("Pairing code was rejected. Check the terminal or restart OOUU for a new code.");
  await input.fill(code);
  await input.press("Enter");
  await view.click();
  await message("MXN 10.00");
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

  // The pure protocol parser has its own unit coverage gate.
  const { lines: lineSummary, branches } = report.getCoverageSummary().data;
  for (const [metric, summary] of [["line", lineSummary], ["branch", branches]]) {
    console.log(`Browser application ${metric} coverage: ${summary.pct}%`);
    assert.ok(summary.total > 0 && summary.covered / summary.total >= 0.9);
  }
});
