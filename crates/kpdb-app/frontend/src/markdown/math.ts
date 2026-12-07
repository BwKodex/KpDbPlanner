// Mathematics in Markdown: `$x^2$` inline and `$$ ... $$` as a block, drawn by
// KaTeX. A markdown-it plugin written against KaTeX itself (one copy of the
// library, so its stylesheet and fonts always match). Rendering never runs
// scripts or fetches anything (`trust: false`); a formula KaTeX cannot parse
// is shown as its source in an error style rather than breaking the comment.
import katex from "katex";
import MarkdownIt from "markdown-it";

function render(tex: string, display: boolean): string {
  try {
    return katex.renderToString(tex, { displayMode: display, throwOnError: false, trust: false, strict: "ignore" });
  } catch {
    return `<code class="math-error">${tex.replace(/[&<>]/g, (c) => `&#${c.charCodeAt(0)};`)}</code>`;
  }
}

/** An opening `$` is a delimiter only when the text after it starts a formula (not a price like `$5`). */
function isOpener(src: string, pos: number): boolean {
  const next = src.charCodeAt(pos + 1);
  return next !== 0x20 && next !== 0x09 && next !== 0x0a && !Number.isNaN(next);
}

function inlineMath(state: any, silent: boolean): boolean {
  const src: string = state.src;
  const start: number = state.pos;
  if (src.charCodeAt(start) !== 0x24 || src.charCodeAt(start + 1) === 0x24) return false;
  if (!isOpener(src, start)) return false;
  // find the closing `$`: unescaped, not preceded by whitespace, not followed by a digit
  let end = start + 1;
  for (;;) {
    end = src.indexOf("$", end);
    if (end === -1) return false;
    if (src.charCodeAt(end - 1) === 0x5c) {
      end++; // `\$` is a dollar sign inside the formula
      continue;
    }
    break;
  }
  const before = src.charCodeAt(end - 1);
  const after = src.charCodeAt(end + 1);
  if (before === 0x20 || before === 0x09 || (after >= 0x30 && after <= 0x39) || end === start + 1) return false;
  if (!silent) {
    const token = state.push("math_inline", "math", 0);
    token.markup = "$";
    token.content = src.slice(start + 1, end);
  }
  state.pos = end + 1;
  return true;
}

function blockMath(state: any, startLine: number, endLine: number, silent: boolean): boolean {
  let pos: number = state.bMarks[startLine] + state.tShift[startLine];
  let max: number = state.eMarks[startLine];
  if (state.sCount[startLine] - state.blkIndent >= 4) return false;
  if (state.src.slice(pos, pos + 2) !== "$$") return false;
  pos += 2;
  // Scan ahead even in silent mode: an opener with no closer is ordinary text,
  // and a closer followed by more text on its line is not a block formula.
  const lines: string[] = [];
  let lastLine = startLine;
  let text: string = state.src.slice(pos, max);
  let closed = false;
  for (;;) {
    const at = text.indexOf("$$");
    if (at !== -1) {
      if (text.slice(at + 2).trim()) return false; // `$$x$$ and more`
      if (text.slice(0, at).trim()) lines.push(text.slice(0, at));
      closed = true;
      break;
    }
    if (lastLine > startLine || text.trim()) lines.push(text);
    lastLine++;
    if (lastLine >= endLine) break;
    pos = state.bMarks[lastLine] + state.tShift[lastLine];
    max = state.eMarks[lastLine];
    text = state.src.slice(pos, max);
  }
  if (!closed) return false;
  if (silent) return true;
  state.line = lastLine + 1;
  const token = state.push("math_block", "math", 0);
  token.block = true;
  token.content = lines.join("\n");
  token.map = [startLine, state.line];
  token.markup = "$$";
  return true;
}

export function mathPlugin(md: InstanceType<typeof MarkdownIt>): void {
  md.inline.ruler.after("escape", "math_inline", inlineMath);
  md.block.ruler.after("blockquote", "math_block", blockMath, { alt: ["paragraph", "reference", "blockquote", "list"] });
  const rules = md.renderer.rules as unknown as Record<string, (tokens: { content: string }[], idx: number) => string>;
  rules.math_inline = (tokens, idx) => render(tokens[idx].content, false);
  rules.math_block = (tokens, idx) => `<p class="math-block">${render(tokens[idx].content, true)}</p>\n`;
}
