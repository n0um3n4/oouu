import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { once } from "node:events";
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import gifenc from "gifenc";
import gifuct from "gifuct-js";
import { chromium } from "playwright";
import pngjs from "pngjs";
import { downloadSalesDraft, readPreviewSession, root } from "./browser-preview.mjs";

const { GIFEncoder, applyPalette } = gifenc;
const palette = [
  [255, 255, 255], [12, 17, 27], [13, 21, 36], [20, 28, 43],
  [26, 38, 57], [51, 65, 89], [242, 246, 254], [170, 183, 205], [179, 154, 255],
  [251, 86, 43], [251, 1, 112], [93, 1, 251], [2, 226, 197],
];
const levels = [0, 51, 102, 153, 204, 255];
for (const red of levels) {
  for (const green of levels) {
    for (const blue of levels) palette.push([red, green, blue]);
  }
}
for (let level = 10; level <= 250; level += 10) palette.push([level, level, level]);
const { PNG } = pngjs;
const { parseGIF, decompressFrames } = gifuct;
const [mode, python] = process.argv.slice(2);
assert.ok(["--write", "--check"].includes(mode) && python, "Expected --write or --check and a Python interpreter");
const file = join(root, "docs/media/sales-import-demo.gif");

async function fingerprint() {
  const paths = execFileSync("git", ["ls-files", "-z", "--", "apps/ui", "crates",
    "deploy", "examples", "scripts", "tools", "workers", "schemas", "models/catalog",
    "quality/demo-result.json", "Cargo.lock",
    "Cargo.toml", "Makefile", "oouu.png", "rust-toolchain.toml"], { cwd: root, encoding: "utf8" });
  const hash = createHash("sha256");
  for (const path of paths.split("\0").filter(Boolean)) {
    hash.update(path).update("\0");
    hash.update(createHash("sha256").update(await readFile(join(root, path))).digest());
  }
  return hash.digest("hex");
}

function withFingerprint(bytes, digest) {
  const comment = Buffer.from(`oouu source SHA-256 ${digest}`, "ascii");
  assert.equal(bytes.at(-1), 0x3b, "Expected GIF trailer");
  return Buffer.concat([bytes.subarray(0, -1), Buffer.from([0x21, 0xfe, comment.length]),
    comment, Buffer.from([0, 0x3b])]);
}

async function preparePage(browser, origin, code) {
  const page = await browser.newPage({
    viewport: { width: 900, height: 652 }, deviceScaleFactor: 1, locale: "en-US", timezoneId: "UTC",
    reducedMotion: "reduce", colorScheme: "dark",
  });
  await page.route("**/*", (route) => new URL(route.request().url()).origin === origin
    ? route.continue() : route.abort());
  await page.goto(origin + "/#tasks");
  const pairing = page.getByLabel("Pairing code");
  await pairing.fill(code);
  await page.getByRole("button", { name: "Pair browser" }).click();
  await page.getByRole("button", { name: "Summarize file" }).waitFor();
  assert.equal(await pairing.inputValue(), "");
  const font = await readFile(fileURLToPath(new URL(
    "../node_modules/@fontsource-variable/inter/files/inter-latin-wght-normal.woff2", import.meta.url,
  )));
  await page.evaluate(async (bytes) => {
    const face = new FontFace("Capture Inter", new Uint8Array(bytes), { weight: "100 900" });
    document.fonts.add(await face.load());
    document.documentElement.style.fontFamily = '"Capture Inter", sans-serif';
    for (const element of document.querySelectorAll("pre, code, .digest")) {
      element.style.fontFamily = '"Capture Inter", sans-serif';
    }
    const caption = document.createElement("div");
    caption.id = "recording-caption";
    caption.setAttribute("aria-hidden", "true");
    Object.assign(caption.style, {
      position: "fixed", inset: "auto 0 0", boxSizing: "border-box", minHeight: "48px",
      color: "white", background: "var(--canvas, #0c111b)", padding: "10px 24px",
      fontSize: "19px", fontWeight: "650", pointerEvents: "none", zIndex: "3000",
    });
    document.body.append(caption);
    document.activeElement?.blur();
    await document.fonts.ready;
  }, [...font]);
  return page;
}

async function render(page) {
  const gif = GIFEncoder();
  async function frame(caption, milliseconds) {
    await page.locator("#recording-caption").evaluate((node, text) => { node.textContent = text; }, caption);
    const { width, height, data } = PNG.sync.read(await page.screenshot({ animations: "disabled", caret: "hide" }));
    gif.writeFrame(applyPalette(data, palette), width, height, { palette, delay: milliseconds, repeat: 0 });
  }
  const input = page.getByLabel("Sales spreadsheet");
  const submit = page.getByRole("button", { name: "Summarize file" });
  const check = page.getByRole("button", { name: "Check import" });
  await input.setInputFiles(join(root, "examples", "sales-previous.fixture.csv"));
  await submit.hover();
  await frame("Choose the sample sales file and select Summarize file", 2500);
  await submit.click();
  await check.waitFor();
  await check.hover();
  await frame("Check the import to see the result", 2300);
  const deadline = performance.now() + 150_000;
  while (await check.isVisible()) {
    assert.ok(performance.now() < deadline, "The spreadsheet worker took too long");
    await check.click();
    await page.locator("#import-controls:enabled").waitFor();
    if (await check.isVisible()) await delay(500);
  }
  const status = await page.locator("#import-status").textContent();
  assert.equal(status, "Sales summary verified.");
  assert.equal(await page.locator("#import-total").textContent(), "MXN 3.50");
  assert.equal(await page.locator("#import-rows").textContent(), "2");
  await page.locator("#import-status").evaluate((node) => node.scrollIntoView({ block: "start" }));
  await page.mouse.move(895, 2);
  await frame("The two sales add up to MXN 3.50", 2500);
  await page.getByText("Review email draft", { exact: true }).click();
  const download = page.getByRole("link", { name: "Download email draft (.txt)" });
  await download.evaluate((node) => node.scrollIntoView({ block: "center" }));
  await download.hover();
  await frame("Open the email draft and download it", 3500);
  const text = await downloadSalesDraft(page);
  assert.ok(text.startsWith("Subject: Sales summary\n") && text.includes("Total: MXN 3.50\n"));
  await page.getByRole("link", { name: "Workflows", exact: true }).click();
  await page.locator("#workflow-status").getByText("The workflow is ready.").waitFor();
  await page.getByRole("button", { name: "Select output from sales", exact: true }).click();
  const inputPort = page.getByRole("button", { name: "Connect summary for report", exact: true });
  assert.equal(await inputPort.isEnabled(), true);
  await inputPort.hover();
  await frame("Select an output and choose a matching input", 2600);
  await inputPort.click();
  assert.equal(await page.getByRole("combobox", { name: /^summary for report/ }).inputValue(), "sales.summary");
  await frame("Connect steps in a workflow of your own", 3000);
  await page.getByRole("button", { name: "Save as a task", exact: true }).click();
  const taskDetails = page.getByRole("form", { name: "Task details" });
  await taskDetails.getByLabel("Task name", { exact: true }).fill("Weekly sales");
  await taskDetails.getByRole("button", { name: "Save task", exact: true }).hover();
  await frame("Name your workflow and save it as a task", 2800);
  await taskDetails.getByRole("button", { name: "Cancel", exact: true }).click();
  await page.getByRole("link", { name: "Tasks", exact: true }).click();
  await page.getByRole("button", { name: "Templates", exact: true }).click();
  await page.getByRole("button", { name: "Use template" }).first().waitFor();
  await page.locator("#task-library").evaluate((node) => node.scrollIntoView({ block: "start" }));
  await page.mouse.move(895, 2);
  await frame("Start from a template and save it as your own task", 3000);
  await page.getByRole("button", { name: "Use template" }).first().click();
  await page.getByText("Task added.", { exact: true }).waitFor();
  await page.getByRole("button", { name: "Repeat", exact: true }).click();
  await page.locator("#task-schedule").waitFor();
  await page.locator("#task-schedule").evaluate((node) => node.scrollIntoView({ block: "start" }));
  await page.mouse.move(895, 2);
  await frame("Choose when your task should repeat", 3000);
  await page.getByRole("button", { name: "Close repeat settings" }).click();
  await page.getByRole("button", { name: "Templates", exact: true }).click();
  await page.getByRole("listitem").filter({ hasText: /^Check my spending/ })
    .getByRole("button", { name: "Use template" }).click();
  await page.getByLabel("Choose a CSV for spending columns").setInputFiles(join(root, "examples", "spending.fixture.csv"));
  await page.getByText("Choose the date, description, and amount columns.", { exact: true }).waitFor();
  const spendingDate = page.getByRole("combobox", { name: /^Date column/ });
  assert.equal(await spendingDate.inputValue(), "Date");
  await spendingDate.hover();
  await frame("Match your spending columns once and reuse them", 3000);
  await page.getByRole("button", { name: "Save task", exact: true }).click();
  await page.getByRole("listitem").filter({ hasText: /^Check my spending/ })
    .getByRole("button", { name: "Run now", exact: true }).click();
  await page.getByRole("link", { name: "Today", exact: true }).click();
  await page.locator("#today-waiting").getByText("Check my spending", { exact: true }).waitFor();
  await page.locator("#today").evaluate((node) => node.scrollIntoView({ block: "start" }));
  await page.mouse.move(895, 2);
  await frame("See which tasks need a file or a review", 3000);
  gif.finish();
  return gif.bytes();
}

async function capture() {
  const child = spawn(python, ["-B", "-m", "scripts.launch_readme_preview"], {
    cwd: root, stdio: ["ignore", "pipe", "inherit"],
  });
  const exited = once(child, "exit");
  let browser;
  try {
    const { origin, code } = await Promise.race([
      readPreviewSession(child),
      exited.then(([status]) => { throw new Error(`Preview stopped during setup (${status})`); }),
      delay(180_000, undefined, { ref: false }).then(() => { throw new Error("Preview startup timed out"); }),
    ]);
    browser = await chromium.launch({ args: ["--font-render-hinting=none"] });
    const page = await preparePage(browser, origin, code);
    return await render(page);
  } finally {
    await browser?.close();
    if (child.exitCode === null && child.signalCode === null) child.kill("SIGINT");
    await exited;
  }
}

const digest = await fingerprint();
const bytes = withFingerprint(await capture(), digest);
if (mode === "--write") {
  await writeFile(file, bytes);
} else {
  compareRecording(await readFile(file), bytes, digest);
}

function compareRecording(saved, current, digest) {
  const message = "The README demo is out of date. Run make readme-gif.";
  assert.ok(saved.subarray(-90).includes(Buffer.from(digest)), message);
  if (saved.equals(current)) return;
  const recorded = decompressFrames(parseGIF(saved), true);
  const fresh = decompressFrames(parseGIF(current), true);
  assert.equal(recorded.length, fresh.length, message);
  for (const [index, frame] of fresh.entries()) {
    const expected = recorded[index];
    assert.deepEqual(expected.dims, frame.dims, message);
    assert.equal(expected.delay, frame.delay, message);
    let different = 0;
    for (let pixel = 0; pixel < frame.patch.length; pixel += 4) {
      if (frame.patch[pixel] !== expected.patch[pixel] ||
          frame.patch[pixel + 1] !== expected.patch[pixel + 1] ||
          frame.patch[pixel + 2] !== expected.patch[pixel + 2]) {
        different += 1;
      }
    }
    // Platform rasterization can change the edge pixels of a few glyphs.
    // The source fingerprint must still match exactly.
    assert.ok(different <= frame.patch.length / 4000, message + " Frame " + (index + 1) + ".");
  }
}
