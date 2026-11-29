// A comment editor: a plain textarea over the stored text plus a Markdown
// preview. Previewing never rewrites the stored text, and editing commits the
// typed text exactly, with one exception: browsers normalise a textarea's
// line breaks to LF, so a comment that was stored with CRLF is committed back
// with CRLF (and is not committed at all if the author changed nothing).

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

  const root = document.createElement("div");
  root.className = "comment-editor";
  root.append(area, preview);
  return root;
}
