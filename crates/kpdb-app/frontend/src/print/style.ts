// The look of a printed page. The diagram's own rules (`.group rect`,
// `.table .name`, ...) live in style.css and read CSS variables; a print page
// sets those variables itself, so a page is light on paper even when the app
// is dark, and dark only when the user asks for it. Greyscale is the light
// page plus `filter: grayscale(1)`, which also greys the Group colour
// overrides the scene draws as inline fills.
import type { Orientation, Paper } from "./tiling";

export const PRINT_CSS = `
.print-page {
  --bg: #ffffff; --text: #1f2328; --muted: #59636e; --border: #d1d9e0;
  --table-bg: #fff7ec; --table-border: #e0952f; --table-head-text: #151b2c; --stripe: rgba(150, 90, 0, 0.08);
  --group-bg: #eef1f8; --group-border: #8c98b4; --selected: #1f6fe0;
  --rule: #8c959f; --band: rgba(9, 105, 218, 0.07); --mark: #1f2328; --cell: #d1242f;
  background: var(--bg); color: var(--text);
  font-family: system-ui, -apple-system, "Segoe UI", Roboto, sans-serif;
  margin: 0; padding: 0; overflow: hidden; position: relative;
  break-after: page; page-break-after: always; break-inside: avoid;
  -webkit-print-color-adjust: exact; print-color-adjust: exact;
}
.print-page[data-print-theme="dark"] {
  --bg: #0b101b; --text: #f0f6fc; --muted: #9ba7c0; --border: #27324c;
  --table-bg: #2a1e12; --table-border: #a85a0a; --table-head-text: #fff4de; --stripe: rgba(255, 255, 255, 0.06);
  --group-bg: #151c2e; --group-border: #3a4766; --selected: #7fd6ff;
  --rule: #3a4766; --band: rgba(92, 178, 255, 0.14); --mark: #f0f6fc; --cell: #ffa733;
}
.print-page[data-print-theme="greyscale"] {
  --bg: #ffffff; --text: #1a1a1a; --muted: #595959; --border: #d0d0d0;
  --table-bg: #ffffff; --table-border: #6b6b6b; --table-head-text: #ffffff; --stripe: rgba(0, 0, 0, 0.06);
  --group-bg: #efefef; --group-border: #8c8c8c; --selected: #404040;
  --rule: #8c8c8c; --band: rgba(64, 64, 64, 0.08); --mark: #1a1a1a; --cell: #333333;
  filter: grayscale(1);
}
.print-root { display: none; }
.print-root.show { display: block; }
.print-page { flex: none; }
@media print {
  html, body { height: auto !important; display: block !important; background: #fff !important; }
  body > *:not(.print-root) { display: none !important; }
  .print-root { display: block !important; }
}
.print-page svg { display: block; }
.print-page .paper { fill: var(--bg); }
.print-page .p-head, .print-page .p-foot { fill: var(--text); font-weight: 600; }
.print-page .p-head.dim { fill: var(--muted); font-weight: 400; }
.print-page .p-rule { stroke: var(--rule); stroke-width: 1; }
.print-page .frame { fill: none; stroke: var(--rule); stroke-width: 1; }
.print-page .band { fill: var(--band); stroke: var(--rule); stroke-width: 1; stroke-dasharray: 5 4; }
.print-page .edge-label { fill: var(--muted); font-weight: 600; paint-order: stroke; stroke: var(--bg); stroke-width: 4; }
.print-page .reg-mark line { stroke: var(--mark); stroke-width: 1; }
.print-page .map-cell { fill: none; stroke: var(--cell); stroke-width: 1.5; }
.print-page .map-blank { fill: none; stroke: var(--rule); stroke-width: 1; stroke-dasharray: 3 4; }
.print-page .map-num { fill: var(--cell); font-weight: 700; paint-order: stroke; stroke: var(--bg); stroke-width: 4; }
.print-page .node { cursor: default; }
`;

/** The CSS `size` for @page: a named paper and its orientation. */
export function pageSizeRule(paper: Paper, orientation: Orientation): string {
  const name = paper === "Letter" ? "letter" : paper;
  return `@page { size: ${name} ${orientation}; margin: 0; }`;
}
