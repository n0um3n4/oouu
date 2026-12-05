import type { WorkspaceRequest } from "./workflow_editor.js";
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
  needs: { name: string; kind: "csv" | "xlsx" }[];
  results: { name: string; text: string }[];
};

export class TaskActivity {
  private readonly panel = document.querySelector<HTMLDetailsElement>("#task-activity")!;
  private readonly list = document.querySelector<HTMLOListElement>("#task-activity-list")!;
  private readonly detail = document.querySelector<HTMLElement>("#task-activity-detail")!;
  private readonly status = document.querySelector<HTMLElement>("#task-activity-status")!;
  private readonly filter = document.querySelector<HTMLInputElement>("#task-activity-filter")!;
  private readonly keys = new Map<number, string>();
  private records: Run[] = [];
  private selected?: number;
  private timer?: number;

  constructor(private readonly request: WorkspaceRequest,
      private readonly changed: () => Promise<void>) {
    this.panel.addEventListener("toggle", () => {
      if (this.panel.open) void this.perform(() => this.refresh());
      else window.clearTimeout(this.timer);
    });
    this.filter.addEventListener("input", () => this.render());
  }

  async start(task: Task) {
    const key = this.keys.get(task.id) ?? crypto.randomUUID().replaceAll("-", "");
    this.keys.set(task.id, key);
    const run = await taskResponse<{ id: number }>(this.request("/api/tasks/" + task.id + "/run",
      {}, { "Idempotency-Key": key }));
    this.keys.delete(task.id);
    this.panel.open = true;
    await this.refresh();
    await this.open(run.id);
    await this.changed();
  }

  async refresh(before?: number) {
    const query = before === undefined ? "" : "?before=" + before;
    const { runs } = await taskResponse<{ runs: Run[] }>(this.request("/api/activity" + query));
    this.records = before === undefined ? runs : [...this.records, ...runs];
    this.render(runs.length === 50);
  }

  private async perform(change: () => Promise<void>) {
    try {
      await change();
    } catch (error) {
      this.status.textContent = error instanceof Error ? error.message : "Could not check the run.";
    }
  }

  private render(more = false) {
    const query = this.filter.value.toLowerCase().trim();
    const records = this.records.filter((run) =>
      [run.title, labels[run.state] ?? "", ...run.tags].some((part) => part.toLowerCase().includes(query)));
    this.list.replaceChildren(...records.map((run) => {
      const li = document.createElement("li");
      const button = action(run.title + " · " + (labels[run.state] ?? run.state), "eye",
        () => void this.perform(() => this.open(run.id)));
      const timing = document.createElement("small");
      timing.textContent = date(run.scheduled ?? run.created);
      li.append(button, timing);
      return li;
    }));
    const last = this.records.at(-1);
    if (more && last) {
      const li = document.createElement("li");
      li.append(action("Show older runs", "arrow-path", () => void this.perform(() => this.refresh(last.id))));
      this.list.append(li);
    }
    if (this.records.length === 0) {
      this.status.textContent = "Your runs will appear here.";
    }
  }

  async revisit(id: number) {
    this.panel.open = true;
    this.detail.replaceChildren();
    await this.open(id);
    this.detail.querySelector<HTMLInputElement>('input[type="file"]')?.focus();
  }

  private async open(id: number) {
    this.selected = id;
    window.clearTimeout(this.timer);
    const run = await taskResponse<Details>(this.request("/api/activity/" + id));
    if (this.selected !== id) return;
    this.renderDetails(run);
    const index = this.records.findIndex((record) => record.id === id);
    if (index >= 0) this.records[index] = run.run;
    this.render();
    if (["running", "queued"].includes(run.run.state)) {
      this.timer = window.setTimeout(() => void this.perform(() => this.open(id)), 700);
    }
  }

  private renderDetails({ run, events, needs, results }: Details) {
    this.status.textContent = labels[run.state] ?? run.state;
    const title = document.createElement("h3");
    title.textContent = run.title;
    const timeline = document.createElement("ol");
    for (const event of events) {
      const item = document.createElement("li");
      item.textContent = date(event.occurred) + " · " + event.message;
      timeline.append(item);
    }
    const tools = document.createElement("div");
    tools.className = "workflow-tools";
    tools.append(action("Download activity", "arrow-down-tray", () => saveText("task-activity.txt",
      run.title + "\n\n" + Array.from(timeline.children, (item) => item.textContent).join("\n") + "\n")));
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
        this.detail.replaceChildren();
        this.status.textContent = "Run deleted.";
        await this.refresh();
      })));
    }
    this.detail.replaceChildren(title, timeline, tools, ...needs.map((input) => this.fileControl(run.id, input)));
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

  private fileControl(id: number, input: Details["needs"][number]): HTMLElement {
    const field = document.createElement("fieldset");
    const label = document.createElement("label");
    const file = document.createElement("input");
    file.type = "file";
    file.accept = "." + input.kind;
    label.append("File for " + input.name, file);
    const remember = document.createElement("label");
    const checkbox = document.createElement("input");
    checkbox.type = "checkbox";
    remember.append(checkbox, " Reuse this file in future runs");
    const choose = action("Use this file", "arrow-up-tray", () => void this.perform(async () => {
      const selected = file.files?.[0];
      if (!selected) throw new Error("Choose a file first.");
      await taskResponse(this.request("/api/activity/" + id + "/files/" + input.name, selected, {
        "X-OOUU-Filename": encodeURIComponent(selected.name), "X-OOUU-Remember": String(checkbox.checked),
      }));
      await this.open(id);
      await this.changed();
    }));
    field.append(label, remember, choose);
    return field;
  }
}

function date(seconds: number): string {
  return new Date(seconds * 1000).toLocaleString([], {
    dateStyle: "medium", timeStyle: "short",
  });
}
