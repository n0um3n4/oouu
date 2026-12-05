import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { readFile } from "node:fs/promises";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

export const root = fileURLToPath(new URL("../../../", import.meta.url));

async function downloadPreviewText(page, review, label, filename) {
  const link = page.getByRole("link", { name: label });
  if (!(await link.isVisible())) {
    await page.getByText(review, { exact: true }).press("Enter");
  }
  const [download] = await Promise.all([page.waitForEvent("download"), link.click()]);
  assert.equal(download.suggestedFilename(), filename);
  return readFile(await download.path(), "utf8");
}

export function downloadSalesReport(page) {
  return downloadPreviewText(page, "Review report", "Download report (.txt)", "sales-summary.txt");
}

export function downloadSalesDraft(page) {
  return downloadPreviewText(page, "Review email draft", "Download email draft (.txt)", "sales-email-draft.txt");
}

export function start(t, file, args, signal = "SIGTERM", env) {
  const child = spawn(file, args, { cwd: root, env, stdio: ["ignore", "pipe", "inherit"] });
  const exited = once(child, "exit");
  t.after(async () => {
    if (child.exitCode === null && child.signalCode === null) {
      child.kill(signal);
    }
    await exited;
  });
  return { child, exited };
}

export async function readPreviewSession(child, fromLauncher = false) {
  const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
  if (fromLauncher) {
    assert.ok((await lines.next()).value?.startsWith("Open the loopback URL"), "Expected launcher instructions");
  }
  const origin = (await lines.next()).value;
  assert.ok(/^http:\/\/127\.0\.0\.1:[0-9]+$/.test(origin), "Expected a loopback URL");
  const code = (await lines.next()).value?.match(/^Pairing code ([a-zA-Z0-9_-]{43})$/)?.[1];
  assert.ok(code, "Expected a pairing code");
  return { origin, code };
}

export async function previewLauncher(t, python, args, env) {
  const { child, exited } = start(t, python, args, "SIGINT", env);
  const session = await readPreviewSession(child, true);
  return {
    ...session,
    async stop() {
      assert.ok(child.kill("SIGINT"));
      assert.deepEqual(await exited, [130, null]);
    },
  };
}

export function demoLauncher(t, python, stateDirectory, options = []) {
  return previewLauncher(t, python, [
    "-B", "-m", "scripts.launch_preview", "--demos-only", "--state-dir", stateDirectory, ...options,
  ]);
}
