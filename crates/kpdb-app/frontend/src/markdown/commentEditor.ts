// A comment editor: a plain textarea over the stored text plus a Markdown
// preview. Previewing never rewrites the stored text, and editing commits the
// typed text exactly, with one exception: browsers normalise a textarea's
// line breaks to LF, so a comment that was stored with CRLF is committed back
// with CRLF (and is not committed at all if the author changed nothing).

import { setIcon, setTip } from "../toolbar";
import { hydrateMermaid } from "./mermaid";
import { renderMarkdown } from "./render";

export type CommentCommit = (value: string | null) => void;

const MERMAID_DEBOUNCE_MS = 400;

/** Fill `el` with the rendered comment, loading Mermaid only if a diagram is in it. */
export function showMarkdown(el: HTMLElement, text: string): Promise<void> {
  el.innerHTML = renderMarkdown(text);
  return hydrateMermaid(el);
}

export function commentEditor(key: string, value: string | null | undefined, commit: CommentCommit): HTMLElement {
  const stored = value ?? "";
  const crlf = stored.includes("\r\n");
  const area = document.createElement("textarea");
  area.setAttribute("data-key", key);
  area.rows = 3;
  area.value = stored;
  const baseline = area.value; // what the browser shows for the stored text

  const preview = document.createElement("div");
  preview.className = "md-preview";
  preview.setAttribute("data-preview", key);
  void showMarkdown(preview, area.value);

  let timer: ReturnType<typeof setTimeout> | undefined;
  area.addEventListener("input", () => {
    preview.innerHTML = renderMarkdown(area.value);
    clearTimeout(timer);
    timer = setTimeout(() => void hydrateMermaid(preview), MERMAID_DEBOUNCE_MS);
  });
  area.addEventListener("change", () => {
    if (area.value === baseline) return;
    if (area.value.trim() === "") return commit(null);
    commit(crlf ? area.value.replace(/\n/g, "\r\n") : area.value);
  });

  // Longer comments: the same text in a large modal window, with the preview beside it.
  const expand = document.createElement("button");
  expand.type = "button";
  expand.className = "tb-btn comment-expand";
  expand.setAttribute("data-action", "expand-comment");
  setIcon(expand, "expand-editor");
  setTip(expand, "Edit in a larger window");
  expand.addEventListener("click", () => openModal());

  function openModal() {
    const big = document.createElement("textarea");
    big.className = "comment-modal-area";
    big.setAttribute("aria-label", "Comment (Markdown)");
    big.value = area.value;
    const bigPreview = document.createElement("div");
    bigPreview.className = "md-preview comment-modal-preview";
    void showMarkdown(bigPreview, big.value);
    let bigTimer: ReturnType<typeof setTimeout> | undefined;
    big.addEventListener("input", () => {
      area.value = big.value; // the inline editor follows, so closing leaves both the same
      bigPreview.innerHTML = renderMarkdown(big.value);
      preview.innerHTML = renderMarkdown(big.value);
      clearTimeout(bigTimer);
      bigTimer = setTimeout(() => void hydrateMermaid(bigPreview), MERMAID_DEBOUNCE_MS);
    });
    const done = document.createElement("button");
    done.type = "button";
    done.setAttribute("data-action", "close-comment-modal");
    done.textContent = "Done";
    const title = document.createElement("h3");
    title.textContent = "Edit comment";
    const hint = document.createElement("span");
    hint.className = "muted";
    hint.textContent = "Markdown; write maths as $x^2$ or $$ ... $$";
    const body = document.createElement("div");
    body.className = "comment-modal-body";
    body.append(big, bigPreview);
    const buttons = document.createElement("div");
    buttons.className = "dialog-buttons";
    buttons.append(hint, done);
    const dialog = document.createElement("div");
    dialog.className = "dialog comment-modal";
    dialog.setAttribute("role", "dialog");
    dialog.setAttribute("aria-modal", "true");
    dialog.append(title, body, buttons);
    const overlay = document.createElement("div");
    overlay.className = "dialog-overlay";
    overlay.append(dialog);

    const close = () => {
      document.removeEventListener("keydown", onKey, true);
      overlay.remove();
      // commit exactly as if the author had left the inline box
      area.dispatchEvent(new Event("change", { bubbles: true }));
      expand.focus();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        close();
      }
    };
    document.addEventListener("keydown", onKey, true);
    done.addEventListener("click", close);
    overlay.addEventListener("pointerdown", (e) => {
      if (e.target === overlay) close();
    });
    document.body.append(overlay);
    big.focus();
  }

  const areaWrap = document.createElement("div");
  areaWrap.className = "comment-area";
  areaWrap.append(area, expand);
  const root = document.createElement("div");
  root.className = "comment-editor";
  root.append(areaWrap, preview);
  return root;
}
