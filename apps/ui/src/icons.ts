export type Icon = "arrow-down-tray" | "arrow-path" | "arrow-up-tray" | "calendar-days" |
  "check-circle" | "code-bracket" | "document-duplicate" | "envelope" | "exclamation-triangle" |
  "eye" | "link" | "pause" | "play" | "plus" | "sparkles" | "table-cells" | "x-mark";

export function icon(name: Icon): SVGSVGElement {
  const namespace = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(namespace, "svg");
  svg.classList.add("icon");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("focusable", "false");
  const use = document.createElementNS(namespace, "use");
  use.setAttribute("href", `#icon-${name}`);
  svg.append(use);
  return svg;
}

export function iconAction(button: HTMLButtonElement, name: Icon, label: string, hint = label) {
  button.classList.add("icon-action");
  button.setAttribute("aria-label", label);
  button.dataset.tip = hint;
  button.replaceChildren(icon(name));
}

document.addEventListener("keydown", (event) => {
  if (event.key !== "Escape") return;
  for (const button of document.querySelectorAll(".icon-action:hover, .icon-action:focus")) {
    button.setAttribute("data-tip-dismissed", "");
  }
});

for (const event of ["focusout", "pointerout"]) {
  document.addEventListener(event, (change) => {
    if (!(change.target instanceof Element)) return;
    const button = change.target.closest(".icon-action");
    if (button && !(change instanceof MouseEvent && button.contains(change.relatedTarget as Node))) {
      button.removeAttribute("data-tip-dismissed");
    }
  });
}
