import { parsePreview, parseRuns, parseSession, statusLabels } from "./contract.js";
import type { Run } from "./contract.js";

const SESSION_KEY = "oouu.preview.session";

type Session = { kind: "unpaired" } | { kind: "paired"; token: string };

class RequestFailed extends Error {
  constructor(readonly status: number) {
    super(`OOUU replied with HTTP ${status}`);
  }
}

function element<T extends HTMLElement>(id: string, type: { new(): T }): T {
  const item = document.getElementById(id);
  if (!(item instanceof type)) {
    throw new Error(`Missing interface element ${id}`);
  }
  return item;
}

const pairing = element("pairing", HTMLFormElement);
const pairControls = element("pair-controls", HTMLFieldSetElement);
const code = element("pairing-code", HTMLInputElement);
const runControls = element("run-controls", HTMLFieldSetElement);
const workspace = element("workspace", HTMLElement);
const notice = element("notice", HTMLElement);
const list = element("runs", HTMLUListElement);
const preview = element("preview", HTMLElement);
const hint = element("preview-hint", HTMLElement);

let session: Session = readSession();

function readSession(): Session {
  try {
    const token = sessionStorage.getItem(SESSION_KEY);
    if (token !== null) {
      return { kind: "paired", token: parseSession({ token }) };
    }
  } catch {
    // A blocked storage area still allows pairing for the current page.
  }
  return { kind: "unpaired" };
}

function displaySession() {
  pairing.hidden = session.kind === "paired";
  workspace.hidden = session.kind === "unpaired";
}

function changeSession(next: Session) {
  session = next;
  displaySession();
  try {
    if (next.kind === "paired") {
      sessionStorage.setItem(SESSION_KEY, next.token);
    } else {
      sessionStorage.removeItem(SESSION_KEY);
    }
  } catch {
    // The current session remains available in memory.
  }
}

async function request(path: string, token: string, method: "GET" | "POST" = "GET"): Promise<Response> {
  const response = await fetch(path, {
    method,
    headers: { Authorization: `Bearer ${token}` },
    mode: "same-origin",
    referrerPolicy: "same-origin",
    credentials: "omit",
    redirect: "error",
    cache: "no-store",
    signal: AbortSignal.timeout(7000),
  });
  if (!response.ok) {
    throw new RequestFailed(response.status);
  }
  return response;
}

async function perform(action: () => Promise<void>, failure: string) {
  if (runControls.disabled) {
    return;
  }
  const startedPaired = session.kind === "paired";
  pairControls.disabled = true;
  runControls.disabled = true;
  notice.textContent = "";
  try {
    await action();
  } catch (error: unknown) {
    if (error instanceof RequestFailed && error.status === 401) {
      changeSession({ kind: "unpaired" });
      notice.textContent = startedPaired
        ? "Session ended. Restart OOUU for a new pairing code."
        : "Pairing code was rejected. Check the terminal or restart OOUU for a new code.";
    } else {
      notice.textContent = failure;
    }
  } finally {
    pairControls.disabled = false;
    runControls.disabled = false;
    if (pairing.hidden !== startedPaired) {
      const target = pairing.hidden ? element("history-title", HTMLElement) : code;
      target.focus();
    }
  }
}

function clearPreview() {
  preview.hidden = true;
  hint.hidden = false;
}

async function showPreview(id: string, token: string) {
  clearPreview();
  const response = await request(`/api/runs/${id}/preview`, token);
  const saved = parsePreview(await response.json());
  for (const [field, value] of [
    ["total", `${saved.currency} ${saved.total}`],
    ["row-count", String(saved.rows)],
    ["source", saved.source],
    ["source-digest", saved.sourceDigest],
    ["recipient", saved.recipient],
    ["subject", saved.subject],
    ["draft-body", saved.body],
  ] as const) {
    element(field, HTMLElement).textContent = value;
  }
  preview.hidden = false;
  hint.hidden = true;
  notice.textContent = `Showing saved preview for run ${id}.`;
}

function runItem(run: Run, token: string): HTMLLIElement {
  const item = document.createElement("li");
  const name = document.createElement("strong");
  name.textContent = `Run ${run.id}`;
  const detail = document.createElement("span");
  detail.textContent = run.workflowId;
  const status = document.createElement("span");
  status.className = `status ${run.status}`;
  status.textContent = statusLabels[run.status];
  item.append(name, status, detail);
  if (run.status === "succeeded" || run.status === "running") {
    const action = document.createElement("button");
    action.type = "button";
    action.textContent = run.status === "succeeded" ? "View preview" : "Cancel";
    action.setAttribute("aria-label", `${action.textContent} for run ${run.id}`);
    action.addEventListener("click", () => {
      if (run.status === "succeeded") {
        void perform(() => showPreview(run.id, token), "Could not verify this saved preview.");
      } else {
        void perform(async () => {
          await request(`/api/runs/${run.id}/cancel`, token, "POST");
          await refresh(token);
          notice.textContent = `Cancellation requested for run ${run.id}.`;
        }, "Refresh run history to confirm the cancellation status.");
      }
    });
    item.append(action);
  }
  return item;
}

async function refresh(token: string) {
  clearPreview();
  list.replaceChildren();
  const response = await request("/api/runs", token);
  const rows = parseRuns(await response.json());
  list.replaceChildren(...rows.map((run) => runItem(run, token)));
  if (rows.length === 0) {
    notice.textContent = "No runs have been recorded.";
  }
}

pairing.addEventListener("submit", (event) => {
  event.preventDefault();
  const candidate = code.value;
  code.value = "";
  void perform(async () => {
    const response = await request("/api/session", candidate, "POST");
    const token = parseSession(await response.json());
    changeSession({ kind: "paired", token });
    await refresh(token);
  }, "Check that OOUU is running, then try again.");
});

element("refresh", HTMLButtonElement).addEventListener("click", () => {
  if (session.kind === "paired") {
    const { token } = session;
    void perform(() => refresh(token), "Could not refresh run history.");
  }
});

displaySession();
if (session.kind === "paired") {
  const { token } = session;
  void perform(() => refresh(token), "Could not load run history.");
}
