import { parseModelDownload } from "./contract.js";
import type { EvaluationCandidate, ModelDownload } from "./contract.js";
import { icon, iconAction } from "./icons.js";

export type DownloadRequest = (path: string, method: "GET" | "POST") => Promise<unknown>;

type Action = "check" | "download" | "pause";

const messages: Record<ModelDownload["status"], string> = {
  ready: "Ready to download.",
  saved: "Saved file found. Verify it before use.",
  downloading: "Downloading…",
  pausing: "Pausing…",
  paused: "Download paused.",
  verified: "Verified and saved.",
  transfer_failed: "Download interrupted. Check your internet connection and try again.",
  integrity_failed: "The file did not match the catalog. Download it again.",
  storage_full: "Free space in the model directory and try again.",
  busy: "Another session is using the model directory. Try again when it finishes.",
  unavailable: "Could not open model storage. Restart setup to check it.",
};

export function attachModelDownload(item: HTMLLIElement, candidate: EvaluationCandidate, request: DownloadRequest) {
  const { id, sizeBytes } = candidate;
  const path = `/api/model-downloads/${encodeURIComponent(id)}`;
  const notice = document.createElement("span");
  notice.setAttribute("role", "status");
  const progress = document.createElement("progress");
  progress.setAttribute("aria-label", `Download progress for ${id}`);
  progress.max = sizeBytes;
  progress.hidden = true;
  const button = document.createElement("button");
  button.type = "button";
  item.append(notice, progress, button);

  let action: Action = "check";
  let revision = 0;
  let timer: number | undefined;

  function setButton(label: string, next: Action) {
    action = next;
    const accessible = `${label} for ${id}`;
    if (label === "Download") {
      button.classList.remove("icon-action");
      button.setAttribute("aria-label", accessible);
      button.replaceChildren(icon("arrow-down-tray"), label);
    } else {
      const name = next === "pause" ? "pause"
        : next === "check" ? "arrow-path" : label === "Resume download" ? "play" : "check-circle";
      iconAction(button, name, accessible, label);
    }
  }

  function show({ status, receivedBytes }: ModelDownload) {
    const active = status === "downloading" || status === "pausing";
    const message = messages[status];
    if (notice.textContent !== message) {
      notice.textContent = message;
    }
    progress.hidden = !active && (receivedBytes === 0 || receivedBytes === sizeBytes);
    progress.value = receivedBytes;
    button.hidden = status === "verified";
    button.disabled = status === "pausing";
    if (active) {
      setButton("Pause download", "pause");
      timer = window.setTimeout(() => void update("check"), 1000);
    } else if (status === "saved") {
      setButton("Verify saved file", "download");
    } else {
      setButton(receivedBytes > 0 && receivedBytes < sizeBytes ? "Resume download" : "Download", "download");
    }
  }

  async function update(operation: Action) {
    if (!item.isConnected) {
      return;
    }
    window.clearTimeout(timer);
    const attempt = ++revision;
    if (operation !== "check") {
      button.disabled = true;
    }
    try {
      const route = operation === "pause" ? `${path}/pause` : path;
      const reply = await request(route, operation === "check" ? "GET" : "POST");
      if (attempt === revision && item.isConnected) {
        show(parseModelDownload(reply, sizeBytes));
      }
    } catch {
      if (attempt === revision && item.isConnected) {
        notice.textContent = "Could not confirm the download. Check its status to try again.";
        setButton("Check download", "check");
        button.disabled = false;
      }
    }
  }

  setButton("Check download", "check");
  button.addEventListener("click", () => void update(action));
  void update("check");
}
