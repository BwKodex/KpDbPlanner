// A minimal modal confirmation. Resolves true on confirm, false on cancel
// or Escape. The caller can read inputs in `body` after it resolves.
import { button, h } from "./dom";

export function confirmDialog(opts: { title: string; body: HTMLElement; confirmLabel: string }): Promise<boolean> {
  return new Promise((resolve) => {
    const finish = (answer: boolean) => {
      overlay.remove();
      document.removeEventListener("keydown", onKey, true);
      resolve(answer);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") finish(false);
    };
    const overlay = h(
      "div",
      { class: "dialog-overlay" },
      h(
        "div",
        { class: "dialog", role: "alertdialog", "aria-modal": "true" },
        h("h3", {}, opts.title),
        opts.body,
        h(
          "div",
          { class: "dialog-buttons" },
          button("Cancel", "cancel", () => finish(false)),
          button(opts.confirmLabel, "confirm", () => finish(true), "danger"),
        ),
      ),
    );
    document.addEventListener("keydown", onKey, true);
    document.body.append(overlay);
    overlay.querySelector<HTMLButtonElement>("[data-action='cancel']")?.focus();
  });
}
