import type { WorkspaceRequest } from "./workflow_editor.js";
import { TaskFolder } from "./task_folder.js";
import { taskResponse } from "./task_library.js";
import type { Task } from "./task_library.js";

type Repeat = { frequency: "daily" } | { frequency: "weekly"; days: number[] } |
  { frequency: "monthly"; day: number };
type Rule = { repeat: Repeat; time: string; zone: string };
type Saved = { rule: Rule; next_at: number | null; revision: number };

export class TaskSchedule {
  private task: Task | undefined;
  private readonly folder: TaskFolder;
  private saved: Saved | undefined;
  private readonly dialog = document.querySelector<HTMLDialogElement>("#task-schedule")!;
  private opener: HTMLElement | undefined;
  private readonly form = document.querySelector<HTMLFormElement>("#schedule-form")!;
  private readonly title = document.querySelector<HTMLElement>("#schedule-title")!;
  private readonly frequency = document.querySelector<HTMLSelectElement>("#schedule-frequency")!;
  private readonly time = document.querySelector<HTMLInputElement>("#schedule-time")!;
  private readonly zone = document.querySelector<HTMLInputElement>("#schedule-zone")!;
  private readonly weekdays = document.querySelector<HTMLFieldSetElement>("#schedule-weekdays")!;
  private readonly monthDay = document.querySelector<HTMLInputElement>("#schedule-month-day")!;
  private readonly month = document.querySelector<HTMLElement>("#schedule-month")!;
  private readonly pause = document.querySelector<HTMLButtonElement>("#schedule-pause")!;
  private readonly resume = document.querySelector<HTMLButtonElement>("#schedule-resume")!;
  private readonly upcoming = document.querySelector<HTMLOListElement>("#schedule-next")!;
  private readonly status = document.querySelector<HTMLElement>("#schedule-status")!;

  constructor(private readonly request: WorkspaceRequest, private readonly changed: () => Promise<void>) {
    this.folder = new TaskFolder(request);
    document.getElementById("schedule-close")?.addEventListener("click", () => this.dialog.close());
    this.dialog.addEventListener("close", () => {
      if (this.dialog.open) return;
      this.task = undefined;
      this.folder.reset();
      if (this.opener?.getClientRects().length) this.opener.focus();
      else document.getElementById("workspace-title")?.focus();
    });
    this.frequency.addEventListener("change", () => this.displayFrequency());
    this.form.addEventListener("submit", (event) => {
      event.preventDefault();
      if (!this.task || !this.form.reportValidity()) return;
      const action = (event.submitter as HTMLElement | null)?.id === "schedule-preview" ? "preview" : "set";
      void this.perform(async () => {
        const task = this.task;
        if (!task) return;
        const rule = this.rule();
        const data = action === "set" ? { action, rule, revision: task.revision } : { action, rule };
        const result = await taskResponse<{ next: number[] }>(this.request(this.path(task), data));
        if (action === "set") {
          await this.changed();
          await this.load(task);
          if (this.task === task && this.dialog.open) this.status.textContent = "Repeat saved.";
        }
        if (this.task === task && this.dialog.open) this.showDates(result.next, rule.zone);
      });
    });
    this.pause.addEventListener("click", () => void this.change("pause"));
    this.resume.addEventListener("click", () => void this.change("resume"));
  }

  async open(task: Task) {
    const selected = { ...task };
    this.task = selected;
    this.folder.reset();
    this.opener = document.activeElement instanceof HTMLElement ? document.activeElement : undefined;
    this.title.textContent = "Repeat " + selected.title;
    this.form.hidden = true;
    this.upcoming.replaceChildren();
    this.status.textContent = "Checking repeat settings…";
    this.dialog.showModal();
    await this.perform(() => this.load(selected));
  }

  close() {
    this.dialog.close();
  }

  private async load(task: Task) {
    if (this.task !== task || !this.dialog.open) return;
    const response = await taskResponse<{ schedule: Saved | null }>(this.request(this.path(task)));
    if (this.task !== task || !this.dialog.open) return;
    this.saved = response.schedule ?? undefined;
    this.form.hidden = false;
    const rule = this.saved?.rule;
    this.frequency.value = rule?.repeat.frequency ?? "weekly";
    this.time.value = rule?.time ?? "09:00";
    this.zone.value = rule?.zone ?? Intl.DateTimeFormat().resolvedOptions().timeZone;
    this.monthDay.value = String(rule?.repeat.frequency === "monthly" ? rule.repeat.day : 1);
    const weekdays = rule?.repeat.frequency === "weekly" ? rule.repeat.days : [1];
    for (const input of this.weekdays.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')) {
      input.checked = weekdays.includes(Number(input.value));
    }
    this.displayFrequency();
    const next = this.saved?.next_at;
    this.pause.hidden = next == null;
    this.resume.hidden = this.saved === undefined || next != null;
    this.status.textContent = this.saved === undefined ? "Choose when it should repeat."
      : next == null ? "Repeats are paused."
        : this.saved.revision !== task.revision ? "Repeats use the earlier saved steps. Save this schedule to use your latest changes."
          : "Next run";
    this.showDates(next == null ? [] : [next], this.zone.value);
    await this.perform(() => this.folder.open(task));
  }

  private async change(action: "pause" | "resume") {
    const task = this.task;
    if (!task) return;
    await this.perform(async () => {
      await taskResponse(this.request(this.path(task), { action }));
      await this.changed();
      await this.load(task);
    });
  }

  private path(task: Task) {
    return "/api/tasks/" + task.id + "/schedule";
  }

  private rule(): Rule {
    const time = this.time.value;
    const zone = this.zone.value.trim();
    switch (this.frequency.value) {
      case "monthly": return { time, zone, repeat: { frequency: "monthly", day: Number(this.monthDay.value) } };
      case "weekly": {
        const days = Array.from(this.weekdays.querySelectorAll<HTMLInputElement>("input:checked"), ({ value }) => Number(value));
        return { time, zone, repeat: { frequency: "weekly", days } };
      }
      default: return { time, zone, repeat: { frequency: "daily" } };
    }
  }

  private displayFrequency() {
    this.weekdays.hidden = this.frequency.value !== "weekly";
    this.month.hidden = this.frequency.value !== "monthly";
  }

  private showDates(dates: number[], zone: string) {
    this.upcoming.replaceChildren(...dates.map((seconds) => {
      const item = document.createElement("li");
      item.textContent = new Date(seconds * 1000).toLocaleString([], {
        dateStyle: "long", timeStyle: "short", timeZone: zone,
      });
      return item;
    }));
  }

  private async perform(change: () => Promise<void>) {
    try {
      await change();
    } catch (error) {
      this.status.textContent = error instanceof Error ? error.message : "Could not save the repeat.";
    }
  }
}
