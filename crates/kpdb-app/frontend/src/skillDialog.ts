// "Save agent skill to Project...": after the core saved the Agent skill, show
// where the files went and the instruction block to paste into the user's own
// instructions file, with a Copy button. Nothing is written for the user.

import type { SkillSaved } from "./generated/SkillSaved";

export interface SkillDialogDeps {
  /** Puts text on the clipboard (the app passes `navigator.clipboard.writeText`). */
  copy: (text: string) => Promise<void>;
}

/** Fill `container` with the result and show it; Close hides it again. */
export function showSkillSaved(container: HTMLElement, saved: SkillSaved, deps: SkillDialogDeps): void {
  container.replaceChildren();
  container.className = "dialog-overlay";

  const dialog = document.createElement("div");
  dialog.className = "dialog skill-dialog";
  dialog.setAttribute("role", "dialog");
  dialog.setAttribute("aria-label", "Agent skill saved");

  const title = document.createElement("h3");
  title.textContent = "Agent skill saved";
  dialog.append(title);

  const files = document.createElement("ul");
  for (const f of saved.files) {
    const li = document.createElement("li");
    li.textContent = `${f.outcome}: ${f.path}`;
    files.append(li);
  }
  dialog.append(files);

  const hint = document.createElement("p");
  hint.textContent = "Paste this into your agent's instructions file. KpDbPlanner does not edit it for you.";
  dialog.append(hint);

  const block = document.createElement("pre");
  block.className = "skill-block";
  block.textContent = saved.instruction_block;
  dialog.append(block);

  const buttons = document.createElement("div");
  buttons.className = "dialog-buttons";
  const copy = document.createElement("button");
  copy.type = "button";
  copy.id = "skill-copy";
  copy.textContent = "Copy";
  copy.addEventListener("click", async () => {
    try {
      await deps.copy(saved.instruction_block);
      copy.textContent = "Copied";
    } catch {
      copy.textContent = "Copy failed";
    }
  });
  const close = document.createElement("button");
  close.type = "button";
  close.id = "skill-close";
  close.textContent = "Close";
  close.addEventListener("click", () => {
    container.hidden = true;
    container.replaceChildren();
  });
  buttons.append(copy, close);
  dialog.append(buttons);

  container.append(dialog);
  container.hidden = false;
}
