import { icon, iconAction } from "./icons.js";
import type { Icon } from "./icons.js";
import type { WorkflowEditor, WorkspaceRequest } from "./workflow_editor.js";

type Definition = { title: string; description: string; tags: string[]; source: string };
export type Task = Definition & {
  id: number;
  revision: number;
  template: boolean;
  archived: boolean;
  copied_from: number | null;
  copied_run: number | null;
  next_at: number | null;
  waiting_run: number | null;
};
type Catalog = { tasks: Task[]; templates: Task[] };
type Starter = { title: string; source: string; tags?: string[]; setup?: boolean };
type Draft = { kind: "blank" } | { kind: "edit"; task: Task } | { kind: "starter"; starter: Starter };

function field<T extends HTMLElement>(id: string, type: { new(): T }): T {
  const node = document.getElementById(id);
  if (!(node instanceof type)) throw new Error("A task workspace control is missing.");
  return node;
}

export function action(label: string, glyph: Icon, run: () => void, compact = false): HTMLButtonElement {
  const button = document.createElement("button");
  button.type = "button";
  if (compact) iconAction(button, glyph, label);
  else button.append(icon(glyph), label);
  button.addEventListener("click", run);
  return button;
}

export async function taskResponse<T>(response: Promise<Response>): Promise<T> {
  const reply = await response;
  const value = await reply.json() as T & { error?: string };
  if (!reply.ok) throw new Error(value.error ?? "Could not open your tasks.");
  return value;
}

export class TaskLibrary {
  private readonly list = field("task-list", HTMLElement);
  private readonly status = field("task-status", HTMLElement);
  private readonly filters = field("task-filter", HTMLInputElement);
  private readonly form = field("task-definition", HTMLFormElement);
  private readonly fields = field("task-fields", HTMLFieldSetElement);
  private readonly definitionTitle = field("task-definition-title", HTMLElement);
  private readonly saveEntry = field("workflow-save-task", HTMLButtonElement);
  private readonly formStatus = field("task-definition-status", HTMLElement);
  private readonly title = field("task-title", HTMLInputElement);
  private readonly description = field("task-description", HTMLInputElement);
  private readonly tags = field("task-tags", HTMLInputElement);
  private items: Catalog = { tasks: [], templates: [] };
  private starters: Starter[] = [];
  private showing: "tasks" | "templates" = "tasks";
  private editing: Task | undefined;

  constructor(private readonly request: WorkspaceRequest, private readonly editor: WorkflowEditor,
      private readonly start: (task: Task) => Promise<void>,
      private readonly repeat: (task: Task) => Promise<void>,
      private readonly revisit: (run: number) => Promise<void>,
      private readonly editWorkflow: () => void,
      private readonly showTasks: () => void) {
    for (const name of ["tasks", "templates"] as const) {
      field("show-" + name, HTMLButtonElement).addEventListener("click", () => {
        this.showing = name;
        this.render();
      });
    }
    field("task-new", HTMLButtonElement).addEventListener("click", () => this.edit());
    this.saveEntry.addEventListener("click", () => this.edit());
    field("task-cancel-edit", HTMLButtonElement).addEventListener("click", () => {
      this.closeEdit();
      this.saveEntry.focus();
    });
    field("workflow-new", HTMLButtonElement).addEventListener("click", () => this.closeEdit());
    this.filters.addEventListener("input", () => this.render());
    this.form.addEventListener("submit", (event) => {
      event.preventDefault();
      const template = (event.submitter as HTMLElement | null)?.id === "task-save-template";
      if (this.fields.disabled) return;
      this.fields.disabled = true;
      this.formStatus.textContent = "";
      void this.perform(() => this.save(template), this.formStatus).finally(() => {
        this.fields.disabled = false;
      });
    });
  }

  private refreshVersion = 0;

  async refresh() {
    const version = ++this.refreshVersion;
    const items = await taskResponse<Catalog>(this.request("/api/tasks"));
    if (version !== this.refreshVersion) return;
    this.items = items;
    this.render();
  }

  perform(change: () => Promise<void>, status = this.status): Promise<void> {
    return change().catch((error: unknown) => {
      status.textContent = error instanceof Error ? error.message : "Could not complete the change.";
    });
  }

  activate(): Promise<void> {
    return this.perform(async () => {
      if (this.starters.length === 0) {
        const catalog = await taskResponse<{ templates: Starter[] }>(this.request("/api/workflows"));
        this.starters = catalog.templates;
      }
      await this.refresh();
    });
  }

  correct(task: Task): Promise<void> {
    return this.edit({ kind: "edit", task });
  }

  private async edit(draft: Draft = { kind: "blank" }) {
    if (this.fields.disabled) return;
    await this.perform(async () => {
      const task = draft.kind === "edit" ? draft.task : undefined;
      const initial = draft.kind === "starter" ? draft.starter : task;
      if (initial) await this.editor.openSource(initial.source);
      else await this.editor.open();
      this.editing = task;
      this.title.value = initial?.title ?? "";
      this.description.value = task?.description ?? "";
      this.tags.value = initial?.tags?.join(", ") ?? "";
      this.formStatus.textContent = "";
      this.definitionTitle.textContent = task ? "Edit " + task.title : "Task details";
      this.form.hidden = false;
      this.saveEntry.hidden = true;
      this.editWorkflow();
      this.title.focus();
    });
  }

  private closeEdit() {
    this.editing = undefined;
    this.form.hidden = true;
    this.saveEntry.hidden = false;
  }

  private async save(template: boolean) {
    const edit = this.editing;
    const details = {
      title: this.title.value, description: this.description.value,
      tags: this.tags.value.split(",").map((tag) => tag.trim()).filter(Boolean),
    };
    const { source } = await this.editor.validateGraph();
    const definition = { ...details, source };
    await taskResponse(this.request("/api/tasks", edit && !template
      ? { action: "update", id: edit.id, expected: edit.revision, definition }
      : { action: "create", definition, template }));
    this.closeEdit();
    this.showing = template || (edit?.template ?? false) ? "templates" : "tasks";
    this.status.textContent = template ? "Template saved." : "Task saved.";
    this.showTasks();
  }

  private async useStarter(starter: Starter) {
    if (starter.setup) {
      this.edit({ kind: "starter", starter });
      return;
    }
    await taskResponse(this.request("/api/tasks", { action: "create", template: false,
      definition: { title: starter.title, source: starter.source, description: "", tags: starter.tags ?? ["Sales"] } }));
    this.showing = "tasks";
    this.status.textContent = "Task added.";
    await this.refresh();
  }

  private async copy(task: Task, template: boolean) {
    await taskResponse(this.request("/api/tasks", { action: "copy", id: task.id, template }));
    this.showing = template ? "templates" : "tasks";
    this.status.textContent = template ? "Template saved." : "Copy added.";
    await this.refresh();
  }

  private render() {
    const query = this.filters.value.trim().toLowerCase();
    const tasks = this.items[this.showing].filter((item) =>
      [item.title, item.description, ...item.tags].some((text) => text.toLowerCase().includes(query)));
    field("show-tasks", HTMLButtonElement).setAttribute("aria-pressed", String(this.showing === "tasks"));
    field("show-templates", HTMLButtonElement).setAttribute("aria-pressed", String(this.showing === "templates"));
    this.list.replaceChildren(...tasks.map((task) => this.card(task)));
    if (this.showing === "templates") {
      for (const starter of this.starters.filter((item) => item.title.toLowerCase().includes(query))) {
        const card = document.createElement("li");
        card.className = "task-card template-card";
        const title = document.createElement("h3");
        title.textContent = starter.title;
        const controls = document.createElement("div");
        controls.className = "task-controls";
        controls.append(action("Use template", "plus", () => void this.perform(() => this.useStarter(starter))));
        card.append(title, controls);
        this.list.append(card);
      }
    }
    if (!this.list.childElementCount) {
      const empty = document.createElement("li");
      empty.className = "task-empty";
      empty.textContent = query ? "No tasks match your search." : "Choose a template or save a workflow as a task.";
      if (!query && this.showing === "tasks") {
        empty.append(action("Browse templates", "document-duplicate", () => {
          this.showing = "templates";
          this.render();
          field("show-templates", HTMLButtonElement).focus();
        }));
      }
      this.list.append(empty);
    }
  }

  private card(task: Task) {
    const card = document.createElement("li");
    card.className = task.template ? "task-card template-card" : "task-card";
    const title = document.createElement("h3");
    title.textContent = task.title;
    card.append(title);
    if (task.description) {
      const description = document.createElement("p");
      description.textContent = task.description;
      card.append(description);
    }
    if (task.tags.length) {
      const tags = document.createElement("ul");
      tags.className = "task-tags";
      tags.setAttribute("aria-label", "Tags");
      for (const tag of task.tags) {
        const item = document.createElement("li");
        item.textContent = tag;
        tags.append(item);
      }
      card.append(tags);
    }
    if (task.next_at !== null) {
      const time = new Date(task.next_at * 1000);
      const next = document.createElement("time");
      next.dateTime = time.toISOString();
      next.append(icon("calendar-days"), "Next run " + time.toLocaleString([], {
        dateStyle: "medium", timeStyle: "short",
      }));
      card.append(next);
    }

    const controls = document.createElement("div");
    controls.className = "task-controls";
    const waiting = task.waiting_run;
    if (task.template) {
      controls.append(action("Use template", "document-duplicate", () => void this.perform(() => this.copy(task, false))));
    } else if (waiting !== null) {
      const status = document.createElement("p");
      status.className = "task-waiting";
      status.append(icon("exclamation-triangle"), "Waiting for a file");
      card.append(status);
      controls.append(action("Choose a file", "arrow-up-tray", () => void this.perform(() => this.revisit(waiting))));
    } else {
      controls.append(action("Run now", "play", () => void this.perform(() => this.start(task))));
    }
    if (!task.template) {
      controls.append(action("Repeat", "calendar-days", () => void this.perform(() => this.repeat(task)), true));
    }
    controls.append(action("Edit", "code-bracket", () => this.edit({ kind: "edit", task }), true));
    card.append(controls);

    const menu = document.createElement("details");
    menu.className = "task-menu";
    const caption = document.createElement("summary");
    caption.textContent = "More actions";
    menu.append(caption);
    if (!task.template) {
      menu.append(action("Make a copy", "document-duplicate", () => void this.perform(() => this.copy(task, false))));
    }
    menu.append(
      action("Save as template", "plus", () => void this.perform(() => this.copy(task, true))),
      action("Archive", "x-mark", () => void this.perform(async () => {
        await taskResponse(this.request("/api/tasks", { action: "archive", id: task.id }));
        this.status.textContent = "Task archived.";
        await this.refresh();
      })),
    );
    const previous = task.copied_run;
    if (previous !== null) {
      const lineage = action("Open original run", "eye", () => void this.perform(() => this.revisit(previous)));
      lineage.className = "task-lineage";
      card.append(lineage);
    } else if (task.copied_from !== null) {
      const source = document.createElement("small");
      source.textContent = "Copied from a saved task or template.";
      card.append(source);
    }
    card.append(menu);
    return card;
  }
}
