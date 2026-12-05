import {
  checkImportId, parseDemoCatalogue, parseDemoReport, parseImportAvailability, parseImportReceipt,
  parsePreview, parseRunHistory, parseSession, parseSetupReport, parseStart, statusLabels,
} from "./contract.js";
import type { ImportEmailDraft, Run, SetupReport } from "./contract.js";
import { attachModelDownload } from "./model_downloads.js";
import type { DownloadRequest } from "./model_downloads.js";
import { icon, iconAction } from "./icons.js";
import { TaskActivity } from "./task_activity.js";
import { TaskSchedule } from "./task_schedule.js";
import { TaskLibrary, taskResponse } from "./task_library.js";
import type { Task } from "./task_library.js";
import { Today } from "./today.js";
import { WorkflowEditor } from "./workflow_editor.js";
import type { WorkspaceRequest } from "./workflow_editor.js";

const SESSION_KEY = "oouu.preview.session";
const viewTitles = { today: "Today", tasks: "Tasks", workflows: "Workflows", activity: "Activity", settings: "Settings" } as const;
type WorkspaceView = keyof typeof viewTitles;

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
const workspaceTitle = element("workspace-title", HTMLElement);
const screens = workspace.querySelectorAll<HTMLElement>("[data-view]");
const viewLinks = workspace.querySelectorAll<HTMLAnchorElement>(".workspace-nav a");
const todayPanel = element("today", HTMLElement);
const todayLink = element("today-link", HTMLAnchorElement);
const tasksPanel = element("task-library", HTMLElement);
const workflowPanel = element("workflow-editor", HTMLDetailsElement);
const activityPanel = element("task-activity", HTMLElement);
const taskLibraryNote = element("task-library-note", HTMLElement);
const settingsNote = element("settings-note", HTMLElement);
const setupGuide = element("setup-guide", HTMLElement);
const setupHost = element("setup-host", HTMLElement);
const setupStorage = element("setup-storage", HTMLElement);
const setupDocker = element("setup-docker", HTMLElement);
const setupNext = element("setup-next", HTMLElement);
const setupModelAdvice = element("setup-model-advice", HTMLElement);
const setupEvaluationAdvice = element("setup-evaluation-advice", HTMLElement);
const setupEvaluation = element("setup-evaluation", HTMLDetailsElement);
const setupHardware = element("setup-hardware", HTMLDListElement);
const setupPlatform = element("setup-platform", HTMLElement);
const setupLinuxMemory = element("setup-linux-memory", HTMLElement);
const setupCgroupMemory = element("setup-cgroup-memory", HTMLElement);
const setupModels = element("setup-models", HTMLElement);
const setupModelList = element("setup-model-list", HTMLUListElement);
const setupModelStorage = element("setup-model-storage", HTMLElement);
const notice = element("notice", HTMLElement);
const list = element("runs", HTMLUListElement);
const preview = element("preview", HTMLElement);
const demoReport = element("demo-report", HTMLElement);
const demoControls = element("demo-controls", HTMLFieldSetElement);
const demoChoice = element("demo-choice", HTMLSelectElement);
const requests = new Map<string, string>();
const hint = element("preview-hint", HTMLElement);
const importForm = element("sales-import", HTMLFormElement);
const importControls = element("import-controls", HTMLFieldSetElement);
const importFile = element("import-file", HTMLInputElement);
const importSubmit = element("submit-import", HTMLButtonElement);
const importCheck = element("check-import", HTMLButtonElement);
const importStatus = element("import-status", HTMLElement);
const importSummary = element("import-summary", HTMLElement);
const importFields = {
  total: element("import-total", HTMLElement),
  rows: element("import-rows", HTMLElement),
  digest: element("import-digest", HTMLElement),
};
const importColumns = element("import-columns", HTMLDListElement);
const importEvidence = element("import-evidence", HTMLDetailsElement);
const importColumnFields = {
  orderId: element("import-order-column", HTMLElement),
  currency: element("import-currency-column", HTMLElement),
  amount: element("import-amount-column", HTMLElement),
};
const importReport = element("import-report", HTMLDetailsElement);
const importReportText = element("import-report-text", HTMLPreElement);
const downloadImportReport = element("download-import-report", HTMLAnchorElement);
const importDraft = element("import-draft", HTMLDetailsElement);
const importDraftSubject = element("import-draft-subject", HTMLElement);
const importDraftBody = element("import-draft-body", HTMLPreElement);
const downloadImportDraft = element("download-import-draft", HTMLAnchorElement);
const importMessages = {
  running: "Import is running. Check again in a moment.",
  complete: "Sales summary verified.",
  rejected: "Could not verify a summary. Check the spreadsheet format and values.",
  low_memory: "Not enough memory to start the import. Free memory and select the spreadsheet again.",
  unavailable: "The import could not finish. Restart the import preview to try again.",
  interrupted: "Import interrupted. Select the spreadsheet again to start a new import.",
};

let session: Session = readSession();
let importKey: string | undefined;
let defaultView: WorkspaceView = "tasks";
let viewRevision = 0;

function viewFromAddress(): WorkspaceView {
  const name = location.hash.slice(1);
  if (name === "today" && todayPanel.hidden) return defaultView;
  return Object.hasOwn(viewTitles, name) ? name as WorkspaceView : defaultView;
}

function renderWorkspace(focus = false) {
  if (focus) viewRevision += 1;
  const view = viewFromAddress();
  if (view !== "tasks") taskSchedule.close();
  workspaceTitle.textContent = viewTitles[view];
  for (const screen of screens) screen.toggleAttribute("data-inactive", screen.dataset.view !== view);
  for (const link of viewLinks) {
    if (link.hash === "#" + view) link.setAttribute("aria-current", "page");
    else link.removeAttribute("aria-current");
  }
  if (view === "tasks" && !tasksPanel.hidden) void taskLibrary.activate();
  if (view === "today" && !todayPanel.hidden) today.refresh();
  if (view === "workflows") workflowPanel.open = true;
  taskActivity.setActive(view === "activity" && !activityPanel.hidden);
  if (focus) workspaceTitle.focus();
}

function navigate(view: WorkspaceView) {
  const fragment = "#" + view;
  if (location.hash !== fragment) history.pushState(null, "", fragment);
  renderWorkspace(true);
}

window.addEventListener("hashchange", () => {
  if (session.kind === "paired") renderWorkspace(true);
});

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
  if (next.kind === "unpaired") {
    taskSchedule.close();
    taskActivity.setActive(false);
    showSetup();
    importForm.hidden = true;
    importFile.value = "";
    importStatus.textContent = "";
    clearImportSummary();
    setImportKey();
  }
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

async function request(
  path: string,
  token: string,
  method: "GET" | "POST" = "GET",
  headers: Readonly<Record<string, string>> = {},
  body: BodyInit | null = null,
  requireSuccess = true,
): Promise<Response> {
  const response = await fetch(path, {
    method,
    body,
    headers: { ...headers, Authorization: `Bearer ${token}` },
    mode: "same-origin",
    referrerPolicy: "same-origin",
    credentials: "omit",
    redirect: "error",
    cache: "no-store",
    signal: AbortSignal.timeout(7000),
  });
  if (requireSuccess && !response.ok) {
    throw new RequestFailed(response.status);
  }
  return response;
}

const workspaceRequest: WorkspaceRequest = (path, data, headers) => {
  if (session.kind !== "paired") return Promise.reject(new Error("Pair your browser to open the workspace."));
  const file = data instanceof File;
  return request(path, session.token, data ? "POST" : "GET",
    { ...headers, ...(data ? { "Content-Type": file ? "application/octet-stream" : "application/json" } : {}) },
    file ? data : data ? JSON.stringify(data) : null, false);
};
const workflowEditor = new WorkflowEditor(workspaceRequest);
const taskActivity: TaskActivity = new TaskActivity(workspaceRequest, async () => {
  await taskLibrary.refresh();
  if (viewFromAddress() === "today") today.refresh();
});
const taskSchedule = new TaskSchedule(workspaceRequest, () => taskLibrary.refresh());
const taskLibrary: TaskLibrary = new TaskLibrary(workspaceRequest, workflowEditor, async (task) => {
  const requestedFrom = viewRevision;
  await taskActivity.start(task);
  if (requestedFrom === viewRevision) navigate("activity");
}, (task) => taskSchedule.open(task), (run) => {
  navigate("activity");
  return taskActivity.revisit(run);
}, () => navigate("workflows"), () => navigate("tasks"));
const today = new Today(todayPanel, workspaceRequest, (run) => {
  navigate("activity");
  return taskActivity.revisit(run);
}, async (task) => {
  await taskLibrary.correct(await taskResponse<Task>(workspaceRequest("/api/tasks/" + task)));
}, async (task) => {
  const item = await taskResponse<Task>(workspaceRequest("/api/tasks/" + task));
  navigate("tasks");
  await taskSchedule.open(item);
});

async function perform(action: () => Promise<void>, failure: string) {
  if (runControls.disabled) {
    return;
  }
  const startedPaired = session.kind === "paired";
  pairControls.disabled = true;
  runControls.disabled = true;
  demoControls.disabled = true;
  importControls.disabled = true;
  notice.textContent = "";
  try {
    await action();
  } catch (error: unknown) {
    if (error instanceof RequestFailed && error.status === 401) {
      changeSession({ kind: "unpaired" });
      notice.textContent = startedPaired
        ? "Session ended. Restart OOUU for a new pairing code."
        : "Pairing code was rejected. Check the terminal or restart OOUU for a new code.";
    } else if (error instanceof RequestFailed && error.status === 507) {
      notice.textContent = "Free space on the drive where OOUU saves runs, then try again.";
    } else {
      notice.textContent = failure;
    }
  } finally {
    pairControls.disabled = false;
    runControls.disabled = false;
    demoControls.disabled = false;
    importControls.disabled = false;
    if (!pairing.hidden && startedPaired) code.focus();
    if (pairing.hidden && !startedPaired && !workspace.contains(document.activeElement)) {
      workspaceTitle.focus();
    }
  }
}

function updateTextDownload(link: HTMLAnchorElement, filename: string, content?: string) {
  const previous = link.getAttribute("href");
  if (previous !== null) {
    URL.revokeObjectURL(previous);
  }
  if (content === undefined) {
    link.removeAttribute("href");
    link.removeAttribute("download");
    return;
  }
  link.href = URL.createObjectURL(new Blob([content], { type: "text/plain;charset=utf-8" }));
  link.download = filename;
}

function updateImportReport(report?: string) {
  importReportText.textContent = report ?? "";
  if (report === undefined) {
    importReport.open = false;
  }
  updateTextDownload(downloadImportReport, "sales-summary.txt", report);
}

function updateImportDraft(draft?: ImportEmailDraft) {
  importDraft.hidden = draft === undefined;
  if (draft === undefined) {
    importDraft.open = false;
  }
  importDraftSubject.textContent = draft?.subject ?? "";
  importDraftBody.textContent = draft?.body ?? "";
  const content = draft === undefined ? undefined : `Subject: ${draft.subject}\n\n${draft.body}`;
  updateTextDownload(downloadImportDraft, "sales-email-draft.txt", content);
}

function clearImportSummary() {
  importSummary.hidden = true;
  importColumns.hidden = true;
  importEvidence.open = false;
  for (const field of [...Object.values(importFields), ...Object.values(importColumnFields)]) {
    field.textContent = "";
  }
  updateImportReport();
  updateImportDraft();
}

function setImportKey(key?: string) {
  importKey = key;
  importSubmit.disabled = key !== undefined;
  importCheck.hidden = key === undefined;
}

async function checkImport(token: string, key: string) {
  try {
    const response = await request(`/api/sales-import/${key}`, token);
    const receipt = parseImportReceipt(await response.json());
    if (receipt.status === "running") {
      importStatus.textContent = receipt.storageExhausted
        ? "Free space where OOUU saves imports, then check import again."
        : importMessages.running;
      return;
    }
    importStatus.textContent = receipt.status === "unavailable" && receipt.retryAllowed
      ? "The previous import could not finish. Select the spreadsheet again to start a new import."
      : importMessages[receipt.status];
    setImportKey();
    importFile.value = "";
    if (receipt.status === "complete") {
      importFields.total.textContent = `MXN ${receipt.total}`;
      importFields.rows.textContent = String(receipt.rows);
      importFields.digest.textContent = receipt.digest;
      const columns = receipt.sourceColumns;
      importColumns.hidden = columns === undefined;
      if (columns) {
        importColumnFields.orderId.textContent = columns.orderId;
        importColumnFields.currency.textContent = columns.currency;
        importColumnFields.amount.textContent = columns.amount;
      }
      updateImportReport(receipt.report);
      updateImportDraft(receipt.draft);
      importSummary.hidden = false;
    }
    importSubmit.disabled = receipt.status === "unavailable" && !receipt.retryAllowed;
  } catch (error: unknown) {
    if (!(error instanceof RequestFailed && error.status === 404)) {
      throw error;
    }
    setImportKey();
    importStatus.textContent = "No receipt is available for this upload. You can summarize the file again.";
  }
}

function clearPreview() {
  preview.hidden = true;
  demoReport.hidden = true;
  hint.hidden = false;
}

async function showPreview(run: Run, token: string) {
  clearPreview();
  if (run.report === "demo") {
    await showDemo(run, token);
    return;
  }
  const { id } = run;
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

async function showDemo(run: Run, token: string) {
  const response = await request(`/api/runs/${run.id}/result`, token);
  const saved = parseDemoReport(await response.json(), run.workflowId);
  element("demo-title", HTMLElement).textContent = saved.title;
  element("demo-result", HTMLElement).replaceChildren(renderValue(saved.result));
  element("demo-sources", HTMLUListElement).replaceChildren(...saved.sources.map((source) => {
    const item = document.createElement("li");
    item.textContent = `${source.name} · ${source.digest}`;
    return item;
  }));
  demoReport.hidden = false;
  hint.hidden = true;
  notice.textContent = `Showing saved preview for run ${run.id}.`;
}

function renderValue(value: unknown): HTMLElement {
  if (Array.isArray(value)) {
    const list = document.createElement("ul");
    for (const entry of value) {
      const item = document.createElement("li");
      item.append(renderValue(entry));
      list.append(item);
    }
    return list;
  }
  if (typeof value === "object" && value !== null) {
    const fields = document.createElement("dl");
    for (const [name, entry] of Object.entries(value)) {
      const label = document.createElement("dt");
      label.textContent = name.replaceAll("_", " ");
      const detail = document.createElement("dd");
      detail.append(renderValue(entry));
      fields.append(label, detail);
    }
    return fields;
  }
  const text = document.createElement("span");
  text.textContent = value === null ? "Unspecified" : String(value);
  return text;
}

async function enqueueRun(path: string, token: string, key: string) {
  const response = await request(path, token, "POST", { "Idempotency-Key": key });
  const run = parseStart(await response.json());
  await refresh(token);
  notice.textContent = `Run ${run} accepted. Refresh runs to see its status.`;
}

function runItem(run: Run, token: string): HTMLLIElement {
  const item = document.createElement("li");
  const name = document.createElement("strong");
  name.textContent = `Run ${run.id}`;
  const detail = document.createElement("span");
  detail.textContent = run.retryOf === null
    ? run.workflowId
    : `${run.workflowId} · Retry of run ${run.retryOf}`;
  const status = document.createElement("span");
  status.className = `status ${run.status}`;
  status.append(icon(run.status === "succeeded" ? "check-circle" : "exclamation-triangle"),
    statusLabels[run.status]);
  item.append(name, status, detail);
  const action = document.createElement("button");
  action.type = "button";
  if (run.status === "succeeded") {
    iconAction(action, "eye", `View preview for run ${run.id}`, "View preview");
    action.addEventListener("click", () => {
      void perform(() => showPreview(run, token), "Could not verify this saved preview.");
    });
  } else if (run.status === "running" || run.status === "queued") {
    iconAction(action, "x-mark", `Cancel for run ${run.id}`, "Cancel");
    action.addEventListener("click", () => {
      void perform(async () => {
        await request(`/api/runs/${run.id}/cancel`, token, "POST");
        await refresh(token);
        notice.textContent = `Cancellation requested for run ${run.id}.`;
      }, "Refresh run history to confirm the cancellation status.");
    });
  } else if (run.retryable) {
    iconAction(action, "arrow-path", `Retry for run ${run.id}`, "Retry");
    let key: string | undefined;
    action.addEventListener("click", () => {
      void perform(async () => {
        key ??= crypto.randomUUID().replaceAll("-", "");
        await enqueueRun(`/api/runs/${run.id}/retry`, token, key);
      }, "Could not confirm the retry. Try again or refresh runs.");
    });
  } else {
    return item;
  }
  item.append(action);
  return item;
}

async function refresh(token: string) {
  clearPreview();
  list.replaceChildren();
  const response = await request("/api/runs", token);
  const { runs, storageExhausted } = parseRunHistory(await response.json());
  list.replaceChildren(...runs.map((run) => runItem(run, token)));
  if (storageExhausted) {
    notice.textContent = "Demo runs are paused. Free space where OOUU saves runs, then refresh runs.";
  } else if (runs.length === 0) {
    notice.textContent = "No runs have been recorded.";
  }
}

function mebibytes(bytes: number): string {
  return Math.floor(bytes / 1024 ** 2).toLocaleString();
}

function showSetupEvaluation(report?: SetupReport, downloadRequest?: DownloadRequest) {
  const hardware = report?.hardware;
  const candidates = report?.evaluationCandidates ?? [];
  const advice = report?.evaluationRecommendation;
  setupModelAdvice.hidden = advice === undefined;
  if (advice?.status === "recommended") {
    setupEvaluationAdvice.textContent = `For CPU evaluation, try ${advice.candidateId}. Estimated memory needed is ${mebibytes(advice.estimatedMemoryBytes)} MiB.`;
  } else {
    setupEvaluationAdvice.textContent = advice?.explanation ?? "";
  }
  setupHardware.hidden = hardware === undefined;
  setupModels.hidden = candidates.length === 0;
  setupEvaluation.hidden = setupHardware.hidden;
  if (setupEvaluation.hidden) {
    setupEvaluation.open = false;
  }
  setupPlatform.textContent = hardware ? `${hardware.os} ${hardware.architecture}` : "";
  const available = hardware?.availableBytes;
  setupLinuxMemory.textContent = typeof available === "number" ? `${mebibytes(available)} MiB` : "Unknown";
  const cgroup = hardware?.visibleCgroup;
  if (cgroup?.status === "limited") {
    setupCgroupMemory.textContent = `${mebibytes(cgroup.headroomBytes)} MiB`;
  } else {
    setupCgroupMemory.textContent = cgroup?.status === "no_visible_limit" ? "No limit visible" : "Unknown";
  }
  const storage = report?.modelStorage;
  setupModelStorage.hidden = storage === undefined;
  setupModelStorage.textContent = storage?.status === "passed"
    ? `Download from Hugging Face to ${report?.mode === "packaged" ? "oouu model storage" : storage.details.directory}. ${mebibytes(storage.details.availableBytes)} MiB free when setup opened.`
    : storage?.action ?? "";
  setupModelList.replaceChildren();
  for (const candidate of candidates) {
    const { id, licenseId, sizeBytes } = candidate;
    const model = document.createElement("li");
    model.className = "model-card";
    const metadata = document.createElement("div");
    metadata.className = "model-metadata";
    const name = document.createElement("strong");
    name.textContent = id;
    const size = document.createElement("span");
    size.title = `${sizeBytes.toLocaleString()} bytes`;
    size.textContent = `${(sizeBytes / 1024 ** 2).toLocaleString([], { maximumFractionDigits: 1 })} MiB`;
    const details = document.createElement("span");
    details.className = "model-spec";
    details.append(size, ` · ${licenseId} · Evaluation candidate`);
    metadata.append(name, details);
    model.append(metadata);
    setupModelList.append(model);
    if (storage?.status === "passed" && downloadRequest) {
      attachModelDownload(model, candidate, downloadRequest);
    }
  }
}

function showSetup(report?: SetupReport, downloadRequest?: DownloadRequest) {
  setupGuide.hidden = report === undefined;
  settingsNote.hidden = report !== undefined;
  setupStorage.textContent = "";
  setupDocker.textContent = "";
  setupNext.hidden = true;
  showSetupEvaluation(report, downloadRequest);
  if (!report) {
    return;
  }
  setupHost.hidden = report.mode === "packaged";
  if (report.mode === "packaged") return;
  const { storage, docker } = report;
  setupStorage.textContent = storage.status === "passed"
    ? `Local write verified. ${mebibytes(storage.details.availableBytes)} MiB free.`
    : `Action needed. ${storage.action}`;
  if (docker.status === "passed") {
    const { engineVersion, engineMemoryBytes, workerMemoryBytes } = docker.details;
    setupDocker.textContent = `Docker ${engineVersion} reports ${mebibytes(engineMemoryBytes)} MiB total. The import worker needs ${mebibytes(workerMemoryBytes)} MiB.`;
    setupNext.hidden = storage.status !== "passed";
  } else {
    setupDocker.textContent = `Action needed. ${docker.action}`;
  }
}

async function loadWorkspace(token: string) {
  const setup = await request("/api/setup", token);
  showSetup(parseSetupReport(await setup.json()), async (path, method) => {
    const response = await request(path, token, method);
    return response.json();
  });
  await refresh(token);
  const response = await request("/api/demos", token);
  const catalogue = parseDemoCatalogue(await response.json());
  demoChoice.replaceChildren(...catalogue.map(({ id, title }) => new Option(title, id)));
  const savedTasks = catalogue.length > 0;
  todayPanel.hidden = !savedTasks;
  todayLink.hidden = !savedTasks;
  demoControls.hidden = !savedTasks;
  tasksPanel.hidden = !savedTasks;
  activityPanel.hidden = !savedTasks;
  taskLibraryNote.hidden = savedTasks;
  const imports = await request("/api/sales-import", token);
  const availability = parseImportAvailability(await imports.json());
  importForm.hidden = !availability.enabled;
  setupNext.hidden ||= availability.enabled;
  defaultView = savedTasks ? "today" : availability.enabled ? "tasks" : "activity";
  renderWorkspace();
  if (availability.latest !== undefined) {
    setImportKey(availability.latest);
    await checkImport(token, availability.latest);
  }
}

importForm.addEventListener("submit", (event) => {
  event.preventDefault();
  if (session.kind !== "paired" || importKey !== undefined) {
    return;
  }
  const file = importFile.files?.[0];
  if (!file || file.size < 1 || file.size > 1024 * 1024) {
    importStatus.textContent = "Choose a nonempty spreadsheet up to 1 MiB.";
    return;
  }
  const format = file.name.toLowerCase().match(/\.(csv|xlsx)$/)?.[1];
  if (format === undefined) {
    importStatus.textContent = "Choose a CSV or XLSX file.";
    return;
  }
  const { token } = session;
  void perform(async () => {
    const key = crypto.randomUUID().replaceAll("-", "");
    setImportKey(key);
    importStatus.textContent = "Check import to look for an upload receipt.";
    let response: Response;
    try {
      response = await request(`/api/sales-import/${format}`, token, "POST", {
        "Content-Type": "application/octet-stream", "Idempotency-Key": key,
      }, file);
    } catch (error: unknown) {
      if (error instanceof RequestFailed && error.status === 507) {
        setImportKey();
        importStatus.textContent = "Free space where OOUU saves imports, then summarize the file again.";
        return;
      }
      clearImportSummary();
      throw error;
    }
    clearImportSummary();
    checkImportId(await response.json(), key);
    importStatus.textContent = "Upload accepted. Check import to see the result.";
  }, "Could not confirm the upload. Check import for a receipt.");
});

importCheck.addEventListener("click", () => {
  if (session.kind === "paired" && importKey !== undefined) {
    const { token } = session;
    const key = importKey;
    void perform(() => checkImport(token, key), "Could not confirm import status. Check import again.");
  }
});

function startExample(id: string) {
  if (session.kind === "paired") {
    const { token } = session;
    const requestedFrom = viewRevision;
    void perform(async () => {
      const key = requests.get(id) ?? crypto.randomUUID().replaceAll("-", "");
      requests.set(id, key);
      await enqueueRun(`/api/demos/${id}/run`, token, key);
      requests.delete(id);
      if (viewRevision === requestedFrom) navigate("activity");
    }, "The request could not be confirmed. Run the same example to retry.");
  }
}
element("start-demo", HTMLButtonElement).addEventListener("click", () => startExample(demoChoice.value));
element("today-sample", HTMLButtonElement).addEventListener("click", () => startExample("monthly-spending"));

pairing.addEventListener("submit", (event) => {
  event.preventDefault();
  const candidate = code.value;
  code.value = "";
  void perform(async () => {
    const response = await request("/api/session", candidate, "POST");
    const token = parseSession(await response.json());
    changeSession({ kind: "paired", token });
    await loadWorkspace(token);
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
  void perform(() => loadWorkspace(token), "Could not load run history.");
}
