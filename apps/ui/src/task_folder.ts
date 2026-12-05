import type { Validation, WorkspaceRequest } from "./workflow_editor.js";
import { taskResponse } from "./task_library.js";
import type { Task } from "./task_library.js";

type Rule = { port: string; prefix: string };

export class TaskFolder {
  private task: Task | undefined;
  private scopes: Rule[] = [];
  private readonly panel = document.querySelector<HTMLElement>("#folder-settings")!;
  private readonly status = document.querySelector<HTMLElement>("#folder-status")!;
  private readonly connect = document.querySelector<HTMLButtonElement>("#folder-connect")!;
  private readonly disconnect = document.querySelector<HTMLButtonElement>("#folder-disconnect")!;
  private readonly form = document.querySelector<HTMLFormElement>("#folder-rule")!;
  private readonly port = document.querySelector<HTMLSelectElement>("#folder-port")!;
  private readonly prefix = document.querySelector<HTMLInputElement>("#folder-prefix")!;

  constructor(private readonly request: WorkspaceRequest) {
    this.connect.addEventListener("click", () => void this.change({ action: "connect" }));
    this.disconnect.addEventListener("click", () => void this.change({ action: "disconnect" }));
    this.port.addEventListener("change", () => this.select());
    this.form.addEventListener("submit", (event) => {
      event.preventDefault();
      const task = this.task;
      if (task) void this.change({
        action: "watch", task: task.id, revision: task.revision,
        port: this.port.value, prefix: this.prefix.value.trim(),
      });
    });
  }

  reset() {
    this.task = undefined;
    this.panel.hidden = true;
    this.form.hidden = true;
  }

  async open(task: Task) {
    this.task = task;
    const state = await taskResponse<{ available: boolean; connected: boolean }>(this.request("/api/folder"));
    if (this.task !== task) return;
    this.panel.hidden = false;
    if (!state.available) {
      this.connect.hidden = true;
      this.disconnect.hidden = true;
      this.form.hidden = true;
      this.status.textContent = "Start the Docker bundle with --choose-folder to select a watched folder.";
      return;
    }
    this.connect.hidden = state.connected;
    this.disconnect.hidden = !state.connected;
    this.form.hidden = !state.connected;
    this.status.textContent = state.connected ? "Folder connected." : "Connect your chosen folder to pick up new files.";
    if (!state.connected) return;
    const workflow = await taskResponse<Validation>(this.request("/api/workflows/validate", { source: task.source }));
    const rules = await taskResponse<{ rules: Rule[] }>(this.request("/api/tasks/" + task.id + "/watch"));
    if (this.task !== task) return;
    this.scopes = rules.rules;
    const prior = this.port.value;
    this.port.replaceChildren(...workflow.graph.inputs.map((input) => {
      const option = document.createElement("option");
      option.value = input.name;
      option.textContent = input.name + " (" + input.kind.toUpperCase() + ")";
      return option;
    }));
    if (workflow.graph.inputs.some((input) => input.name === prior)) this.port.value = prior;
    this.select();
  }

  private select() {
    this.prefix.value = this.scopes.find(({ port }) => port === this.port.value)?.prefix ?? "";
  }

  private async change(data: object) {
    const task = this.task;
    if (!task) return;
    try {
      await taskResponse(this.request("/api/folder", data));
      if (this.task !== task) return;
      await this.open(task);
      if (this.task === task && "action" in data && data.action === "watch") this.status.textContent = "File choice saved.";
    } catch (error) {
      if (this.task !== task) return;
      this.status.textContent = error instanceof Error ? error.message : "Could not change the folder settings.";
    }
  }
}
