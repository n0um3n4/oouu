import { icon, iconAction } from "./icons.js";
import type { Icon } from "./icons.js";

export type WorkspaceRequest = (path: string, data?: object | File, headers?: Record<string, string>) => Promise<Response>;
type Port = "csv" | "xlsx" | "rows" | "summary" | "text";
type Input = { name: string; kind: "csv" | "xlsx" };
type Step = { name: string; op: string; args: Record<string, string> };
export type Graph = { name: string; inputs: Input[]; steps: Step[]; outputs: Record<string, string> };
type Operation = { op: string; name: string; label: string; input: string; accepts: Port[]; output: string; produces: Port };
type Catalog = { operations: Operation[]; templates: { title: string; source: string }[] };
export type Validation = { graph: Graph; source: string };
type Candidate = { value: string; label: string; kind: Port };

function control<T extends HTMLElement>(id: string, element: { new(): T }): T {
  const found = document.getElementById(id);
  if (!(found instanceof element)) throw new Error("The workflow editor is missing a control.");
  return found;
}

function option(value: string, text: string) {
  const item = document.createElement("option");
  item.value = value;
  item.textContent = text;
  return item;
}

export function saveText(name: string, text: string) {
  const url = URL.createObjectURL(new Blob([text], { type: "text/plain;charset=utf-8" }));
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = name;
  anchor.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export class WorkflowEditor {
  private readonly panel = control("workflow-editor", HTMLDetailsElement);
  private readonly name = control("workflow-name", HTMLInputElement);
  private readonly source = control("workflow-source", HTMLTextAreaElement);
  private readonly status = control("workflow-status", HTMLParagraphElement);
  private readonly files = control("workflow-files", HTMLOListElement);
  private readonly steps = control("workflow-steps", HTMLOListElement);
  private readonly results = control("workflow-results", HTMLOListElement);
  private readonly taskChoice = control("operation-choice", HTMLSelectElement);
  private readonly templates = control("workflow-example", HTMLSelectElement);
  private catalog?: Catalog;
  private graph?: Graph;

  constructor(private readonly request: WorkspaceRequest) {
    this.panel.addEventListener("toggle", () => {
      if (this.panel.open && !this.catalog) void this.perform(() => this.prepare());
    });
    this.templates.addEventListener("change", () => void this.perform(async () => {
      const chosen = this.templates.value;
      const template = chosen === "" ? undefined : this.catalog?.templates[Number(chosen)];
      if (template) await this.openSource(template.source);
    }));
    control("workflow-new", HTMLButtonElement).addEventListener("click", () => {
      this.source.value = "";
      this.show({ name: "my-workflow", inputs: [{ kind: "csv", name: "file" }], steps: [], outputs: {} });
      this.status.textContent = "Add steps and choose what to keep.";
    });
    control("workflow-add-file", HTMLButtonElement).addEventListener("click", () => this.addFile());
    control("workflow-add-step", HTMLButtonElement).addEventListener("click", () => this.addStep());
    control("workflow-add-output", HTMLButtonElement).addEventListener("click", () => this.addOutput());
    control("workflow-validate", HTMLButtonElement).addEventListener("click", () => void this.perform(async () => {
      await this.validateGraph();
    }));
    control("workflow-load-source", HTMLButtonElement).addEventListener("click", () => void this.perform(async () => {
      await this.openSource(this.source.value);
    }));
    control("workflow-export", HTMLButtonElement).addEventListener("click", () => void this.perform(async () => {
      const validated = await this.validateGraph();
      saveText(validated.graph.name + ".oouu", validated.source);
    }));
    const upload = control("workflow-import", HTMLInputElement);
    upload.addEventListener("change", () => void this.perform(async () => {
      const file = upload.files?.[0];
      upload.value = "";
      if (!file) return;
      if (file.size > 24 * 1024) throw new Error("Choose a workflow script up to 24 KiB.");
      await this.openSource(await file.text());
    }));
  }

  async open() {
    if (!this.catalog) await this.prepare();
    this.panel.open = true;
  }

  async openSource(source: string) {
    await this.open();
    this.source.value = source;
    await this.validate({ source });
  }

  async validateGraph(): Promise<Validation> {
    if (!this.graph) throw new Error("Choose or create a workflow first.");
    return this.validate({ graph: { ...this.graph, name: this.name.value } });
  }

  private async validate(data: object): Promise<Validation> {
    const response = await this.request("/api/workflows/validate", data);
    const value = await response.json() as Validation & { error?: string };
    if (!response.ok) throw new Error(value.error ?? "Could not check the workflow.");
    this.source.value = value.source;
    this.show(value.graph);
    this.status.textContent = "The workflow is ready.";
    return value;
  }

  private async prepare() {
    const response = await this.request("/api/workflows");
    if (!response.ok) throw new Error("Could not load the steps. Reopen Workflows to try again.");
    this.catalog = await response.json() as Catalog;
    this.templates.replaceChildren(option("", "Choose a bundled workflow"), ...this.catalog.templates.map((item, index) =>
      option(String(index), item.title)));
    this.taskChoice.replaceChildren(...this.catalog.operations.map((op) => option(op.op, op.label)));
    const first = this.catalog.templates[0];
    if (!this.graph && first) await this.validate({ source: first.source });
  }

  private async perform(action: () => Promise<void>) {
    try {
      await action();
    } catch (error) {
      this.status.textContent = error instanceof Error ? error.message : "Could not open the workflow.";
    }
  }

  private addFile() {
    const graph = this.graph;
    if (!graph || graph.inputs.length >= 8) return;
    graph.inputs.push({ name: uniqueName(graph, "file"), kind: "csv" });
    this.render();
  }

  private addStep() {
    const graph = this.graph;
    const spec = this.catalog?.operations.find(({ op }) => op === this.taskChoice.value);
    if (!graph || !spec || graph.steps.length >= 32) return;
    const value = this.sources(graph).find(({ kind }) => spec.accepts.includes(kind))?.value ?? "";
    graph.steps.push({ name: uniqueName(graph, "step"), op: spec.op, args: { [spec.input]: value } });
    this.render();
  }

  private addOutput() {
    const graph = this.graph;
    if (!graph || Object.keys(graph.outputs).length >= 8) return;
    const name = uniqueName(graph, "result");
    graph.outputs[name] = this.sources(graph).find(({ kind }) => kind === "text")?.value ?? "";
    this.render();
  }

  private show(graph: Graph) {
    this.graph = graph;
    this.name.value = graph.name;
    this.render();
  }

  private render() {
    const graph = this.graph;
    if (!graph) return;
    const choices = this.sources(graph);
    this.files.replaceChildren();
    this.steps.replaceChildren();
    this.results.replaceChildren();
    for (const input of graph.inputs) {
      const type = picker("File type for " + input.name, [
        { value: "csv", label: "CSV", kind: "csv" },
        { value: "xlsx", label: "XLSX", kind: "xlsx" },
      ], input.kind, (value) => { input.kind = value === "xlsx" ? "xlsx" : "csv"; this.render(); });
      this.files.append(this.card(input.name, "File input", "table-cells", type, () => {
        graph.inputs = graph.inputs.filter((file) => file !== input);
        disconnect(graph, input.name);
        this.render();
      }));
    }
    for (const step of orderedSteps(graph)) {
      const spec = this.catalog?.operations.find(({ op }) => op === step.op);
      if (!spec) continue;
      const inputs = choices.filter(({ kind, value }) => spec.accepts.includes(kind) && value !== step.name + "." + spec.output);
      const connection = picker(spec.input + " for " + step.name, inputs, step.args[spec.input] ?? "",
        (value) => { step.args[spec.input] = value; });
      this.steps.append(this.card(spec.label, step.name + " · " + spec.output + " (" + spec.produces + ")", "link", connection, () => {
        graph.steps = graph.steps.filter((node) => node !== step);
        disconnect(graph, step.name + "." + spec.output);
        this.render();
      }));
    }
    for (const [name, value] of Object.entries(graph.outputs)) {
      const connection = picker("Source for " + name, choices.filter(({ kind }) => kind === "text"), value,
        (next) => { graph.outputs[name] = next; });
      this.results.append(this.card(name, "Saved result", "arrow-down-tray", connection, () => {
        delete graph.outputs[name];
        this.render();
      }));
    }
  }

  private sources(graph: Graph): Candidate[] {
    const sources: Candidate[] = graph.inputs.map(({ name, kind }) => ({ value: name, label: name, kind }));
    for (const node of graph.steps) {
      const spec = this.catalog?.operations.find(({ op }) => op === node.op);
      if (spec) sources.push({ value: node.name + "." + spec.output, label: spec.label + " · " + node.name, kind: spec.produces });
    }
    return sources;
  }

  private card(title: string, detail: string, glyph: Icon, connection: HTMLLabelElement, remove: () => void) {
    const node = document.createElement("li");
    const name = document.createElement("strong");
    name.append(icon(glyph), title);
    const note = document.createElement("small");
    note.textContent = detail;
    const button = document.createElement("button");
    button.type = "button";
    iconAction(button, "x-mark", "Remove " + title, "Remove");
    button.addEventListener("click", remove);
    node.append(name, button, note, connection);
    return node;
  }
}

function orderedSteps(graph: Graph): Step[] {
  const remaining = [...graph.steps];
  const names = new Set(remaining.map((step) => step.name));
  const placed = new Set<string>();
  const order: Step[] = [];
  while (remaining.length) {
    const step = remaining.find((candidate) => Object.values(candidate.args).every((source) => {
      const upstream = source.split(".", 1)[0] ?? "";
      return !names.has(upstream) || placed.has(upstream);
    }));
    if (!step) return [...order, ...remaining];
    order.push(step);
    placed.add(step.name);
    remaining.splice(remaining.indexOf(step), 1);
  }
  return order;
}

function disconnect(graph: Graph, source: string) {
  for (const step of graph.steps) {
    for (const [port, value] of Object.entries(step.args)) {
      if (value === source) delete step.args[port];
    }
  }
  for (const [name, value] of Object.entries(graph.outputs)) {
    if (value === source) graph.outputs[name] = "";
  }
}

function uniqueName(graph: Graph, prefix: string): string {
  const names = new Set([...graph.inputs.map((item) => item.name), ...graph.steps.map((item) => item.name),
    ...Object.keys(graph.outputs)]);
  let index = 1;
  while (names.has(prefix + "-" + index)) index += 1;
  return prefix + "-" + index;
}

function picker(label: string, options: Candidate[], value: string, update: (value: string) => void) {
  const item = document.createElement("label");
  const select = document.createElement("select");
  select.replaceChildren(option("", "Choose a connection"), ...options.map((choice) =>
    option(choice.value, choice.label + " (" + choice.kind + ")")));
  select.value = options.some((choice) => choice.value === value) ? value : "";
  select.addEventListener("change", () => update(select.value));
  item.append(label, select);
  return item;
}
