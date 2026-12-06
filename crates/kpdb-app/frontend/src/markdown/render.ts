// Markdown (CommonMark) to sanitised HTML for comments.
//
// Two independent layers: markdown-it runs with `html: false`, so raw HTML in
// the source is escaped to text rather than parsed, and the result is then
// passed through DOMPurify as defence in depth (it also covers link schemes).
// This never touches the stored comment text; it only produces a view.

import DOMPurify from "dompurify";
import MarkdownIt from "markdown-it";
import { mathPlugin } from "./math";

const md = new MarkdownIt("commonmark", { html: false, linkify: false });
md.use(mathPlugin);

// A ```mermaid fence becomes a placeholder block that `hydrateMermaid` turns
// into a diagram later (lazily). The source stays in the DOM as text so it is
// also the fallback when the diagram is invalid.
const defaultFence = md.renderer.rules.fence!;
md.renderer.rules.fence = (tokens, idx, options, env, self) => {
  const tok = tokens[idx];
  if (tok.info.trim().split(/\s+/)[0] === "mermaid") {
    return `<pre class="mermaid-block" data-mermaid="pending"><code>${md.utils.escapeHtml(tok.content)}</code></pre>\n`;
  }
  return defaultFence(tokens, idx, options, env, self);
};

// Images would make the webview fetch their URL: show the alt text instead.
md.renderer.rules.image = (tokens, idx) =>
  `<span class="md-image">${md.utils.escapeHtml(tokens[idx].content)}</span>`;

const PURIFY = {
  // `mathMl`: KaTeX's accessible MathML twin of each formula
  USE_PROFILES: { html: true, mathMl: true },
  ADD_ATTR: ["data-mermaid", "encoding"],
  ALLOWED_URI_REGEXP: /^(?:https?|mailto):/i,
};

export function renderMarkdown(src: string): string {
  return DOMPurify.sanitize(md.render(src), PURIFY) as unknown as string;
}
