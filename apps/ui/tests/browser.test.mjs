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

function start(t, file, args, signal = "SIGTERM") {
  const child = spawn(file, args, { cwd: root, stdio: ["ignore", "pipe", "inherit"] });
  const exited = once(child, "exit");
  t.after(async () => {
    if (child.exitCode === null && child.signalCode === null) {
      child.kill(signal);
    }
    await exited;
  });
  return { child, exited };
}

async function previewServer(t, directory, options = []) {
  const { child } = start(t, api, ["0", directory, dist, ...options]);
  const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
  const origin = (await lines.next()).value;
  assert.match(origin, /^http:\/\/127\.0\.0\.1:[0-9]+$/);
  const code = (await lines.next()).value?.slice("Pairing code ".length);
  assert.equal(code?.length, 43);
  return { origin, code };
}

async function demoLauncher(t, python, stateDirectory) {
  const { child, exited } = start(t, python, [
    "-m", "scripts.launch_preview", "--demos-only", "--state-dir", stateDirectory,
  ], "SIGINT");
  const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
  assert.match((await lines.next()).value, /^Open the loopback URL/);
  const origin = (await lines.next()).value;
  assert.match(origin, /^http:\/\/127\.0\.0\.1:[0-9]+$/);
  const code = (await lines.next()).value?.slice("Pairing code ".length);
  assert.equal(code?.length, 43);
  return {
    origin,
    code,
    async stop() {
      assert.ok(child.kill("SIGINT"));
      assert.deepEqual(await exited, [130, null]);
    },
  };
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

  const stateDirectory = join(directory, "demo history");
  const demo = await demoLauncher(t, python, stateDirectory);
  const demoPage = await context.newPage();
  demoPage.setDefaultTimeout(5000);
  await demoPage.coverage.startJSCoverage();
  await demoPage.goto(demo.origin);
  const demoCode = demoPage.getByLabel("Pairing code");
  await demoCode.fill(demo.code);
  await demoCode.press("Enter");
  await demoPage.getByLabel("Bundled example").selectOption("repair-quotes");
  const startButton = demoPage.getByRole("button", { name: "Run example" });
  const refreshDemos = demoPage.getByRole("button", { name: "Refresh runs" });
  const viewDemo = async (id) => {
    const saved = demoPage.getByRole("button", { name: `View preview for run ${id}` });
    const deadline = performance.now() + 5000;
    while (!(await saved.isVisible())) {
      if (performance.now() >= deadline) {
        assert.fail(`Run ${id} did not complete. Run history is ${await demoPage.locator("#runs").innerText()}`);
      }
      await delay(50);
      await refreshDemos.click();
      await demoPage.locator("#run-controls:enabled").waitFor();
    }
    await saved.click();
  };
  const startRoute = `${demo.origin}/api/demos/repair-quotes/run`;
  await demoPage.route(startRoute, async (route) => {
    const accepted = await route.fetch();
    assert.equal(accepted.status(), 202);
    await route.abort();
  });
  await startButton.click();
  await demoPage.getByText("The request could not be confirmed. Run the same example to retry.").waitFor();
  await demoPage.unroute(startRoute);
  await startButton.click();
  await demoPage.getByText("Run 1 accepted. Refresh runs to see its status.").waitFor();
  await viewDemo(1);
  await demoPage.getByRole("heading", { name: "Compare repair quotes" }).waitFor();
  await demoPage.getByText("Unspecified", { exact: true }).waitFor();
  await demoPage.getByText("Source files and SHA-256 digests", { exact: true }).click();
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
    await demoPage.getByLabel("Bundled example").selectOption(choice.id);
    await startButton.click();
    await demoPage.getByText(`Run ${id} accepted. Refresh runs to see its status.`).waitFor();
    await viewDemo(id);
    await demoPage.getByRole("heading", { name: choice.title }).waitFor();
  }
  assert.equal(await demoPage.locator("#runs > li").count(), 7);
  await collectApplicationCoverage(demoPage, demo.origin, report);
  await demo.stop();
  const restored = execFileSync(fixture, ["copy-state", stateDirectory, directory], {
    cwd: root, encoding: "utf8", timeout: 10_000,
  }).trimEnd();
  const restarted = await demoLauncher(t, python, restored);
  const reopened = await context.newPage();
  reopened.setDefaultTimeout(5000);
  await reopened.goto(restarted.origin);
  const newCode = reopened.getByLabel("Pairing code");
  await newCode.fill(restarted.code);
  await newCode.press("Enter");
  await reopened.getByRole("button", { name: "View preview for run 1" }).click();
  assert.equal(await reopened.locator("#runs > li").count(), 7);
  await reopened.getByRole("heading", { name: "Compare repair quotes" }).waitFor();
  await reopened.getByText("Source files and SHA-256 digests", { exact: true }).click();
  await reopened.getByText(originalDigest, { exact: true }).waitFor();

  // The pure protocol parser has its own unit coverage gate.
  const { lines: lineSummary, branches } = report.getCoverageSummary().data;
  for (const [metric, summary] of [["line", lineSummary], ["branch", branches]]) {
    console.log(`Browser application ${metric} coverage: ${summary.pct}%`);
    assert.ok(summary.total > 0 && summary.covered / summary.total >= 0.9);
  }
});
