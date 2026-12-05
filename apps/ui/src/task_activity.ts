import type { FileKind, WorkspaceRequest } from "./workflow_editor.js";
import { saveText } from "./workflow_editor.js";
import { action, taskResponse } from "./task_library.js";
import type { Task } from "./task_library.js";

const labels: Record<string, string> = {
  waiting: "Waiting for a file", queued: "Ready to start", running: "Working",
  finished: "Ready to review", failed: "Needs attention", cancelled: "Cancelled",
  interrupted: "Interrupted", skipped: "Skipped",
};

type Run = { id: number; task_id: number; title: string; tags: string[]; created: number; scheduled: number | null; state: string };
type Details = {
  run: Run;
  events: { occurred: number; message: string }[];
  files: Record<string, string>;
  needs: { name: string; kind: FileKind }[];
  results: { name: string; text: string }[];
  comparison: { kind: "ready"; previous_run: number; remaining: number;
    updates: { label: string; before: string | null; after: string | null }[] } |
    { kind: "unavailable"; previous_run: number } | null;
};

export class TaskActivity {
  private readonly list = document.querySelector<HTMLOListElement>("#task-activity-list")!;
  private readonly detail = document.querySelector<HTMLElement>("#task-activity-detail")!;
  private readonly status = document.querySelector<HTMLElement>("#task-activity-status")!;
  private readonly filter = document.querySelector<HTMLInputElement>("#task-activity-filter")!;
  private readonly keys = new Map<number, string>();
  private readonly drafts = new Map<string, HTMLElement>();
  private records: Run[] = [];
  private active = false;
  private hasOlder = false;
  private selected: number | undefined;
  private detailRevision = 0;
  private timer?: number;

  constructor(private readonly request: WorkspaceRequest,
      private readonly changed: () => Promise<void>) {
    this.filter.addEventListener("input", () => this.render());
  }

  setActive(active: boolean) {
    if (active === this.active) return;
    this.active = active;
    window.clearTimeout(this.timer);
    if (active) {
      const selected = this.selected;
      const revision = this.detailRevision;
      const previous = this.records.find((run) => run.id === selected)?.state;
      void this.perform(async () => {
        await this.refresh();
        const latest = this.records.find((run) => run.id === selected)?.state;
        if (this.active && selected !== undefined && revision === this.detailRevision &&
            (latest !== previous || latest === "running" || latest === "queued")) {
          await this.open(selected);
        }
      });
    }
  }

  async start(task: Task) {
    const key = this.keys.get(task.id) ?? crypto.randomUUID().replaceAll("-", "");
    this.keys.set(task.id, key);
    const run = await taskResponse<{ id: number }>(this.request("/api/tasks/" + task.id + "/run",
      {}, { "Idempotency-Key": key }));
    this.keys.delete(task.id);
    await this.refresh();
    await this.open(run.id);
    await this.changed();
  }

  async refresh(before?: number) {
    const query = before === undefined ? "" : "?before=" + before;
    const { runs } = await taskResponse<{ runs: Run[] }>(this.request("/api/activity" + query));
    this.records = before === undefined ? runs : [...this.records, ...runs];
    this.hasOlder = runs.length === 50;
    this.render();
  }

  private async perform(change: () => Promise<void>) {
    try {
      await change();
    } catch (error) {
      this.status.textContent = error instanceof Error ? error.message : "Could not check the run.";
    }
  }

  private render() {
    const query = this.filter.value.toLowerCase().trim();
    const records = this.records.filter((run) =>
      [run.title, labels[run.state] ?? "", ...run.tags].some((part) => part.toLowerCase().includes(query)));
    const focused = this.list.contains(document.activeElement) && document.activeElement instanceof HTMLElement
      ? document.activeElement.dataset.run : undefined;
    this.list.replaceChildren(...records.map((run) => {
      const item = document.createElement("li");
      const title = document.createElement("strong");
      title.textContent = run.title;
      const state = document.createElement("span");
      const known = Object.hasOwn(labels, run.state);
      state.className = "status " + (known ? run.state : "unknown");
      state.textContent = (known && labels[run.state]) || "Status unknown";
      const button = action("", "eye", () => void this.perform(() => this.open(run.id)));
      button.dataset.run = String(run.id);
      button.setAttribute("aria-pressed", String(run.id === this.selected));
      button.append(title, state);
      item.append(button, timestamp(run.scheduled ?? run.created));
      return item;
    }));
    if (focused !== undefined) this.list.querySelector<HTMLButtonElement>(`[data-run="${focused}"]`)?.focus();
    if (records.length === 0) {
      const empty = document.createElement("li");
      empty.textContent = query ? "No runs match your search." : "Your runs will appear here.";
      this.list.append(empty);
    }
    const last = this.records.at(-1);
    if (this.hasOlder && last) {
      const item = document.createElement("li");
      item.append(action("Show older runs", "arrow-path", () => void this.perform(() => this.refresh(last.id))));
      this.list.append(item);
    }
  }

  async revisit(id: number) {
    this.detail.replaceChildren();
    await this.open(id);
    this.detail.querySelector<HTMLInputElement>('input[type="file"]')?.focus();
  }

  private async open(id: number) {
    if (this.selected !== id) this.drafts.clear();
    this.selected = id;
    const revision = ++this.detailRevision;
    window.clearTimeout(this.timer);
    const run = await taskResponse<Details>(this.request("/api/activity/" + id));
    if (revision !== this.detailRevision) return;
    this.renderDetails(run);
    const index = this.records.findIndex((record) => record.id === id);
    if (index >= 0) this.records[index] = run.run;
    this.render();
    if (this.active && ["running", "queued"].includes(run.run.state)) {
      this.timer = window.setTimeout(() => void this.perform(() => this.open(id)), 700);
    }
  }

  private renderDetails({ run, events, files, needs, results, comparison }: Details) {
    this.status.textContent = labels[run.state] ?? run.state;
    const title = document.createElement("h3");
    title.textContent = run.title;
    const timeline = document.createElement("ol");
    timeline.className = "activity-timeline";
    for (const event of events) {
      const item = document.createElement("li");
      const message = document.createElement("p");
      message.textContent = event.message;
      item.append(timestamp(event.occurred), message);
      timeline.append(item);
    }
    const tools = document.createElement("div");
    tools.className = "workflow-tools";
    tools.append(action("Download activity", "arrow-down-tray", () => saveText("task-activity.txt",
      run.title + "\n\n" + events.map(({ occurred, message }) => date(occurred) + " · " + message).join("\n") + "\n")));
    for (const template of [false, true]) {
      tools.append(action(template ? "Save as template" : "Make a copy", "document-duplicate",
        () => void this.perform(async () => {
          await taskResponse(this.request("/api/activity/" + run.id + "/copy", { template }));
          await this.changed();
          this.status.textContent = template ? "Template saved." : "Task copied from this run.";
        })));
    }
    if (["waiting", "queued", "running"].includes(run.state)) {
      tools.append(action("Cancel run", "x-mark", () => void this.perform(async () => {
        await taskResponse(this.request("/api/activity/" + run.id + "/cancel", {}));
        await this.open(run.id);
        await this.changed();
      })));
    }
    if (["finished", "failed", "cancelled", "interrupted", "skipped"].includes(run.state)) {
      tools.append(action("Delete run", "x-mark", () => void this.perform(async () => {
        if (!window.confirm("Delete this run and its saved results?")) return;
        await taskResponse(this.request("/api/activity/" + run.id + "/delete", {}));
        this.selected = undefined;
        this.detailRevision += 1;
        const empty = document.createElement("p");
        empty.textContent = "Choose a run to see what happened.";
        this.detail.replaceChildren(empty);
        this.status.textContent = "Run deleted.";
        await this.refresh();
      })));
    }
    const missing = new Set(needs.map((input) => input.name));
    for (const port of this.drafts.keys()) {
      if (!missing.has(port)) this.drafts.delete(port);
    }
    const inputs = needs.map((input) => {
      const draft = this.drafts.get(input.name) ?? this.fileControl(run.id, input);
      this.drafts.set(input.name, draft);
      return draft;
    });
    this.detail.replaceChildren(title, timeline, tools, ...inputs);
    if (comparison) this.renderComparison(comparison);
    if (Object.keys(files).length > 0) {
      const evidence = document.createElement("details");
      const caption = document.createElement("summary");
      caption.textContent = "Files used";
      const names = document.createElement("ul");
      for (const label of Object.values(files)) {
        const item = document.createElement("li");
        item.textContent = label;
        names.append(item);
      }
      evidence.append(caption, names);
      this.detail.append(evidence);
    }
    for (const result of results) {
      const output = document.createElement("details");
      const summary = document.createElement("summary");
      summary.textContent = result.name === "email-draft" ? "Review email draft" : "Review " + result.name;
      const content = document.createElement("pre");
      content.className = "report-text";
      content.textContent = result.text;
      output.append(summary, content, action("Download " + result.name, "arrow-down-tray",
        () => saveText(result.name + ".txt", result.text)));
      this.detail.append(output);
    }
  }

  private renderComparison(comparison: NonNullable<Details["comparison"]>) {
    const changes = document.createElement("details");
    const summary = document.createElement("summary");
    summary.textContent = "What changed";
    changes.append(summary);
    if (comparison.kind === "unavailable") {
      const notice = document.createElement("p");
      notice.textContent = "The previous result could not be read.";
      changes.append(notice);
      this.detail.append(changes);
      return;
    }
    if (comparison.updates.length === 0) {
      const unchanged = document.createElement("p");
      unchanged.textContent = "The results match the previous run.";
      changes.append(unchanged);
    }
    const list = document.createElement("ul");
    for (const update of comparison.updates) {
      const item = document.createElement("li");
      item.textContent = update.label + " · " + (update.before ?? "New") + " → " + (update.after ?? "Removed");
      list.append(item);
    }
    if (list.childElementCount) changes.append(list);
    if (comparison.remaining) {
      const notice = document.createElement("p");
      notice.textContent = comparison.remaining + " more changes. Open both reports for the full results.";
      changes.append(notice);
    }
    changes.append(action("Open previous run", "eye",
      () => void this.perform(() => this.open(comparison.previous_run))));
    this.detail.append(changes);
  }

  private fileControl(id: number, input: Details["needs"][number]): HTMLElement {
    const field = document.createElement("fieldset");
    const label = document.createElement("label");
    const file = document.createElement("input");
    file.type = "file";
    file.accept = "." + input.kind;
    label.append("File for " + input.name, file);
    field.append(label);
    const notes = input.kind === "txt" ? document.createElement("textarea") : undefined;
    if (notes) {
      const paste = document.createElement("label");
      notes.rows = 4;
      notes.maxLength = 32_768;
      notes.placeholder = "2026-12-07 | Pack the sports kit";
      paste.append("Paste notes", notes);
      field.append(paste);
      file.addEventListener("change", () => { notes.value = ""; });
      notes.addEventListener("input", () => { file.value = ""; });
    }
    const remember = document.createElement("label");
    const checkbox = document.createElement("input");
    checkbox.type = "checkbox";
    remember.append(checkbox, " Reuse this file in future runs");
    const choose = action("Use this file", "arrow-up-tray", () => void this.perform(async () => {
      const selected = file.files?.[0] ?? (notes?.value
        ? new File([notes.value], input.name + ".txt", { type: "text/plain" }) : undefined);
      if (!selected) throw new Error("Choose a file first.");
      await taskResponse(this.request("/api/activity/" + id + "/files/" + input.name, selected, {
        "X-OOUU-Filename": encodeURIComponent(selected.name), "X-OOUU-Remember": String(checkbox.checked),
      }));
      await this.open(id);
      await this.changed();
    }));
    field.append(remember, choose);
    return field;
  }
}

function timestamp(seconds: number): HTMLTimeElement {
  const time = document.createElement("time");
  time.dateTime = new Date(seconds * 1000).toISOString();
  time.textContent = date(seconds);
  return time;
}

function date(seconds: number): string {
  return new Date(seconds * 1000).toLocaleString([], {
    dateStyle: "medium", timeStyle: "short",
  });
}
