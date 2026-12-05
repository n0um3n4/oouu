import { icon, iconAction } from "./icons.js";
import type { Icon } from "./icons.js";

export type WorkspaceRequest = (path: string, data?: object | File, headers?: Record<string, string>) => Promise<Response>;
export type FileKind = "csv" | "xlsx" | "txt" | "ics";
type Port = FileKind | "rows" | "summary" | "text";
type Input = { name: string; kind: FileKind };
type SpendingOptions = { date: string; description: string; amount: string; currency: string;
  date_order: "iso" | "month-first" | "day-first"; charge_sign: "negative" | "positive" };
type Step = { name: string; op: string; args: Record<string, string>; spending?: SpendingOptions };
export type Graph = { name: string; inputs: Input[]; steps: Step[]; outputs: Record<string, string> };
type Operation = { op: string; name: string; label: string; inputs: { name: string; accepts: Port[] }[];
  output: string; produces: Port };
type Catalog = { operations: Operation[]; templates: { title: string; source: string }[] };
export type Validation = { graph: Graph; source: string };
type Candidate = { value: string; label: string; kind: Port };
type Selection = { kind: "idle" } | { kind: "output"; value: string };
type InputPort = { button: HTMLButtonElement; select: HTMLSelectElement };
const fileTypes = [
  { value: "csv", label: "CSV", kind: "csv" }, { value: "xlsx", label: "XLSX", kind: "xlsx" },
  { value: "txt", label: "Text notes", kind: "txt" }, { value: "ics", label: "Calendar", kind: "ics" },
] as const;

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
  private readonly flow = control("workflow-flow", HTMLElement);
  private readonly lines = control("workflow-lines", HTMLCanvasElement);
  private readonly connectionStatus = control("workflow-connection-status", HTMLParagraphElement);
  private readonly outputPorts = new Map<string, HTMLButtonElement>();
  private readonly inputPorts = new Map<string, InputPort>();
  private selection: Selection = { kind: "idle" };
  private readonly taskChoice = control("operation-choice", HTMLSelectElement);
  private readonly templates = control("workflow-example", HTMLSelectElement);
  private catalog?: Catalog;
  private graph?: Graph;
  private catalogRequest: Promise<void> | undefined;
  private revision = 0;

  constructor(private readonly request: WorkspaceRequest) {
    for (const field of [this.name, this.source]) {
      field.addEventListener("input", () => { this.revision += 1; });
    }
    new ResizeObserver(() => this.drawConnections()).observe(this.flow);
    this.flow.addEventListener("keydown", (event) => {
      if (event.key !== "Escape" || this.selection.kind !== "output") return;
      const port = this.outputPorts.get(this.selection.value);
      this.setSelection({ kind: "idle" });
      this.connectionStatus.textContent = "Connection selection cleared.";
      port?.focus();
    });
    this.panel.addEventListener("toggle", () => {
      if (this.panel.open && !this.catalog) void this.perform(() => this.loadCatalog());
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
    if (!this.catalog) await this.loadCatalog();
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
    const revision = ++this.revision;
    const response = await this.request("/api/workflows/validate", data);
    const value = await response.json() as Validation & { error?: string };
    if (revision !== this.revision) throw new Error("Your workflow changed during the check. Check it again.");
    if (!response.ok) throw new Error(value.error ?? "Could not check the workflow.");
    this.source.value = value.source;
    this.show(value.graph);
    this.status.textContent = "The workflow is ready.";
    return value;
  }

  private loadCatalog(): Promise<void> {
    this.catalogRequest ??= this.prepare().finally(() => { this.catalogRequest = undefined; });
    return this.catalogRequest;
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
    const sources = this.sources(graph);
    const args = Object.fromEntries(spec.inputs.map(({ name, accepts }) =>
      [name, sources.find(({ kind }) => accepts.includes(kind))?.value ?? ""]));
    graph.steps.push({ name: uniqueName(graph, "step"), op: spec.op, args });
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
    this.revision += 1;
    const graph = this.graph;
    if (!graph) return;
    const choices = this.sources(graph);
    this.files.replaceChildren();
    this.steps.replaceChildren();
    this.results.replaceChildren();
    this.outputPorts.clear();
    this.inputPorts.clear();
    this.setSelection({ kind: "idle" });
    this.connectionStatus.textContent = "";
    for (const input of graph.inputs) {
      const type = picker("File type for " + input.name, fileTypes, input.kind, (value) => {
        input.kind = fileTypes.find((item) => item.kind === value)?.kind ?? "csv";
        this.render();
      });
      const file = this.card(input.name, "File input", "table-cells", [type], () => {
        graph.inputs = graph.inputs.filter((candidate) => candidate !== input);
        disconnect(graph, input.name);
        this.render();
      });
      file.append(this.outputPort(input.name, input.name));
      this.files.append(file);
    }
    for (const step of orderedSteps(graph)) {
      const spec = this.catalog?.operations.find(({ op }) => op === step.op);
      if (!spec) continue;
      const source = step.name + "." + spec.output;
      const connections = spec.inputs.map(({ name, accepts }) => this.inputPort(name + " for " + step.name,
        choices.filter(({ kind, value }) => accepts.includes(kind) && value !== source), step.args[name] ?? "",
        (value) => { step.args[name] = value; }));
      const card = this.card(spec.label, step.name + " · " + spec.output + " (" + spec.produces + ")", "link", connections, () => {
        graph.steps = graph.steps.filter((node) => node !== step);
        disconnect(graph, source);
        this.render();
      });
      card.append(this.outputPort(source, step.name));
      if (step.op === "spending.review") card.append(this.spendingFields(step));
      this.steps.append(card);
    }
    for (const [name, value] of Object.entries(graph.outputs)) {
      const connection = this.inputPort("Source for " + name, choices.filter(({ kind }) => kind === "text"), value,
        (next) => { graph.outputs[name] = next; });
      this.results.append(this.card(name, "Saved result", "arrow-down-tray", [connection], () => {
        delete graph.outputs[name];
        this.render();
      }));
    }
    this.drawConnections();
  }

  private spendingFields(step: Step) {
    const settings = step.spending ??= { date: "date", description: "description", amount: "amount",
      currency: "MXN", date_order: "iso", charge_sign: "negative" };
    const details = document.createElement("details");
    details.className = "spending-fields";
    details.open = true;
    const title = document.createElement("summary");
    title.textContent = "Spending columns";
    const fileLabel = document.createElement("label");
    const file = document.createElement("input");
    file.type = "file";
    file.accept = ".csv";
    fileLabel.append("Choose a CSV for spending columns", file);
    const status = document.createElement("p");
    status.setAttribute("role", "status");
    details.append(title, fileLabel, status);
    const columnFields = ([
      ["date", "Date column"], ["description", "Description column"], ["amount", "Amount column"],
    ] as const).map(([key, label]) => {
      const field = document.createElement("label");
      const select = document.createElement("select");
      const show = (headings: string[]) => {
        select.replaceChildren(option("", "Choose a column"), ...headings.map((name) => option(name, name)));
        select.value = headings.includes(settings[key]) ? settings[key] : "";
      };
      show(settings[key] ? [settings[key]] : []);
      select.addEventListener("change", () => {
        settings[key] = select.value;
        this.revision += 1;
      });
      field.append(label, select);
      details.append(field);
      return show;
    });
    const choice = <T extends string>(label: string, value: T, choices: readonly (readonly [T, string])[],
        change: (next: T) => void) => {
      const field = document.createElement("label");
      const select = document.createElement("select");
      select.replaceChildren(...choices.map(([value, name]) => option(value, name)));
      select.value = value;
      select.addEventListener("change", () => {
        const selected = choices.find(([value]) => value === select.value);
        if (selected) {
          change(selected[0]);
          this.revision += 1;
        }
      });
      field.append(label, select);
      details.append(field);
    };
    choice("Currency used by the file", settings.currency, ["AUD", "CAD", "CHF", "EUR", "GBP", "MXN", "USD"]
      .map((currency) => [currency, currency] as const), (next) => { settings.currency = next; });
    choice<SpendingOptions["date_order"]>("Date format", settings.date_order, [
      ["iso", "Year-month-day"], ["month-first", "Month/day/year"], ["day-first", "Day/month/year"],
    ], (next) => { settings.date_order = next; });
    choice<SpendingOptions["charge_sign"]>("Money spent appears as", settings.charge_sign, [
      ["negative", "Negative amounts"], ["positive", "Positive amounts"],
    ], (next) => { settings.charge_sign = next; });

    file.addEventListener("change", async () => {
      const selected = file.files?.[0];
      if (!selected) return;
      file.disabled = true;
      status.textContent = "Reading headings…";
      try {
        const response = await this.request("/api/workflows/spending-headings", selected);
        const value = await response.json() as { headings: string[]; error?: string };
        if (!response.ok) throw new Error(value.error ?? "Could not read the CSV headings.");
        if (!details.isConnected) return;
        for (const key of ["date", "description", "amount"] as const) {
          if (!value.headings.includes(settings[key])) settings[key] = "";
        }
        for (const show of columnFields) show(value.headings);
        this.revision += 1;
        status.textContent = "Choose the date, description, and amount columns.";
      } catch (error) {
        status.textContent = error instanceof Error ? error.message : "Could not read the CSV headings.";
      } finally {
        file.disabled = false;
        file.value = "";
      }
    });
    return details;
  }

  private outputPort(value: string, name: string) {
    const output = document.createElement("button");
    output.type = "button";
    output.className = "workflow-port";
    output.setAttribute("aria-label", "Select output from " + name);
    output.setAttribute("aria-pressed", "false");
    output.append(icon("link"), "Output");
    output.addEventListener("click", () => {
      const available = this.setSelection({ kind: "output", value });
      this.connectionStatus.textContent = available
        ? "Output from " + name + " selected. Choose a compatible input."
        : "This workflow has no compatible inputs for that output.";
    });
    this.outputPorts.set(value, output);
    return output;
  }

  private inputPort(label: string, choices: Candidate[], value: string, update: (value: string) => void) {
    const change = (next: string) => {
      update(next);
      this.render();
      this.connectionStatus.textContent = next ? "Connected " + label + "." : "Connection cleared for " + label + ".";
      this.inputPorts.get(label)?.select.focus();
    };
    const field = picker(label, choices, value, change);
    const select = field.querySelector("select")!;
    const button = document.createElement("button");
    button.type = "button";
    button.className = "workflow-port";
    button.disabled = true;
    button.setAttribute("aria-label", "Connect " + label);
    button.append(icon("link"), "Connect");
    button.addEventListener("click", () => {
      if (this.selection.kind === "output") change(this.selection.value);
    });
    this.inputPorts.set(label, { button, select });
    const controls = document.createElement("div");
    controls.className = "workflow-connection";
    controls.append(field, button);
    return controls;
  }

  private setSelection(selection: Selection): boolean {
    this.selection = selection;
    const value = selection.kind === "output" ? selection.value : "";
    let available = false;
    for (const [name, button] of this.outputPorts) {
      button.setAttribute("aria-pressed", String(name === value));
    }
    for (const { button, select } of this.inputPorts.values()) {
      button.disabled = !value || !Array.from(select.options).some((option) => option.value === value);
      available ||= !button.disabled;
    }
    return available;
  }

  private drawConnections() {
    const bounds = this.lines.getBoundingClientRect();
    if (!bounds.width || !bounds.height) return;
    const scale = window.devicePixelRatio;
    this.lines.width = Math.round(bounds.width * scale);
    this.lines.height = Math.round(bounds.height * scale);
    const ctx = this.lines.getContext("2d");
    if (!ctx) return;
    ctx.scale(scale, scale);
    ctx.strokeStyle = getComputedStyle(this.lines).color;
    ctx.lineWidth = 2;
    for (const { button, select } of this.inputPorts.values()) {
      const output = this.outputPorts.get(select.value);
      const from = output?.closest("li")?.getBoundingClientRect();
      const to = button.closest("li")?.getBoundingClientRect();
      if (!output || !from || !to) continue;
      const outlet = output.getBoundingClientRect();
      const inlet = button.getBoundingClientRect();
      const x1 = from.right - bounds.left;
      const y1 = outlet.top + outlet.height / 2 - bounds.top;
      const backward = to.left <= from.left;
      const x2 = (backward ? to.right : to.left) - bounds.left;
      const y2 = inlet.top + inlet.height / 2 - bounds.top;
      const bend = backward ? Math.max(x1, x2) + 14 : (x1 + x2) / 2;
      ctx.beginPath();
      ctx.moveTo(x1, y1);
      ctx.bezierCurveTo(bend, y1, bend, y2, x2, y2);
      ctx.stroke();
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

  private card(title: string, detail: string, glyph: Icon, connections: HTMLElement[], remove: () => void) {
    const node = document.createElement("li");
    const name = document.createElement("strong");
    name.append(icon(glyph), title);
    const note = document.createElement("small");
    note.textContent = detail;
    const button = document.createElement("button");
    button.type = "button";
    iconAction(button, "x-mark", "Remove " + title, "Remove");
    button.addEventListener("click", remove);
    node.append(name, button, note, ...connections);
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

function picker(label: string, options: readonly Candidate[], value: string, update: (value: string) => void) {
  const item = document.createElement("label");
  const select = document.createElement("select");
  select.replaceChildren(option("", "Choose a connection"), ...options.map((choice) =>
    option(choice.value, choice.label + " (" + choice.kind + ")")));
  select.value = options.some((choice) => choice.value === value) ? value : "";
  select.addEventListener("change", () => update(select.value));
  item.append(label, select);
  return item;
}
