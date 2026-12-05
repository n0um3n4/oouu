import { action, taskResponse } from "./task_library.js";
import type { WorkspaceRequest } from "./workflow_editor.js";

type Run = { id: number; task_id: number; title: string; state: "waiting" | "finished" | "failed" | "interrupted" };
type Overview = {
  dates: { id: number; run_id: number; task_id: number; label: string; on: string }[];
  waiting: Run[];
  review: Run[];
  upcoming: { task_id: number; title: string; next_at: number }[];
};

export class Today {
  private revision = 0;
  private readonly status: HTMLElement;
  private readonly dates: HTMLUListElement;
  private readonly datesTitle: HTMLElement;
  private readonly waiting: HTMLUListElement;
  private readonly review: HTMLUListElement;
  private readonly upcoming: HTMLUListElement;
  private readonly reviewTitle: HTMLElement;

  constructor(panel: HTMLElement, private readonly request: WorkspaceRequest,
      private readonly openRun: (id: number) => Promise<void>, private readonly correct: (task: number) => Promise<void>,
      private readonly repeat: (task: number) => Promise<void>) {
    this.status = panel.querySelector<HTMLElement>("#today-status")!;
    this.dates = panel.querySelector<HTMLUListElement>("#today-dates")!;
    this.datesTitle = panel.querySelector<HTMLElement>("#today-dates-title")!;
    this.waiting = panel.querySelector<HTMLUListElement>("#today-waiting")!;
    this.review = panel.querySelector<HTMLUListElement>("#today-review")!;
    this.upcoming = panel.querySelector<HTMLUListElement>("#today-upcoming")!;
    this.reviewTitle = panel.querySelector<HTMLElement>("#today-review-title")!;
    panel.querySelector("#today-refresh")!.addEventListener("click", () => this.refresh());
  }

  refresh() {
    void this.perform(() => this.load());
  }

  private async load() {
    const revision = ++this.revision;
    const latest = await taskResponse<Overview>(this.request("/api/today"));
    if (revision !== this.revision) return;
    const { dates, waiting, review, upcoming } = latest;
    show(this.dates, dates.map((item) => {
      const date = document.createElement("time");
      date.dateTime = item.on;
      date.textContent = item.on;
      return card(item.label, date,
        action("Open source", "eye", () => void this.perform(() => this.openRun(item.run_id))),
        action("Correct", "code-bracket", () => void this.perform(() => this.correct(item.task_id))),
        this.markDone("/api/dates/" + item.id + "/done", this.datesTitle));
    }), "No open dates.");
    show(this.waiting, waiting.map((run) => card(run.title,
      action("Choose a file", "arrow-up-tray", () => void this.perform(() => this.openRun(run.id))))),
    "No tasks need a file.");
    show(this.review, review.map((run) => {
      const status = document.createElement("p");
      status.textContent = run.state === "finished" ? "Results ready." : "This run needs attention.";
      const view = action(run.state === "finished" ? "Open source" : "Open run", "eye",
        () => void this.perform(() => this.openRun(run.id)));
      const edit = action("Correct", "code-bracket", () => void this.perform(() => this.correct(run.task_id)));
      const done = this.markDone("/api/activity/" + run.id + "/review", this.reviewTitle);
      return card(run.title, status, view, edit, done);
    }), "Nothing needs review.");
    show(this.upcoming, upcoming.map((task) => {
      const next = new Date(task.next_at * 1000);
      const time = document.createElement("time");
      time.dateTime = next.toISOString();
      time.textContent = next.toLocaleString([], { dateStyle: "medium", timeStyle: "short" });
      return card(task.title, time,
        action("Repeat settings", "calendar-days", () => void this.perform(() => this.repeat(task.task_id))));
    }), "No upcoming repeats.");
  }

  private markDone(path: string, heading: HTMLElement) {
    const button = action("Mark done", "check-circle", () => {
      button.disabled = true;
      void this.perform(async () => {
        await taskResponse(this.request(path, {}));
        await this.load();
        heading.focus();
        this.status.textContent = "Marked as reviewed.";
      }).finally(() => { button.disabled = false; });
    });
    return button;
  }

  private async perform(operation: () => Promise<void>) {
    this.status.textContent = "";
    try {
      await operation();
    } catch (error) {
      this.status.textContent = error instanceof Error ? error.message : "Could not open Today.";
    }
  }
}

function card(title: string, ...details: HTMLElement[]) {
  const item = document.createElement("li");
  const name = document.createElement("strong");
  name.textContent = title;
  const controls = document.createElement("div");
  controls.className = "task-controls";
  controls.append(...details);
  item.append(name, controls);
  return item;
}

function show(list: HTMLUListElement, items: HTMLLIElement[], empty: string) {
  if (items.length === 0) {
    const message = document.createElement("li");
    message.textContent = empty;
    items.push(message);
  }
  list.replaceChildren(...items);
}
