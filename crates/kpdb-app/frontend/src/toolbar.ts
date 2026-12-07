// The toolbar's icons and tooltips. Buttons in `index.html` name their icon
// (`data-icon`) and their tooltip (`data-tip`); `initToolbar` draws the icons.
// Icons are plain stroke drawings in one 24-unit grid, coloured by the
// button's text colour, so they follow the theme. Tooltips are drawn by CSS
// from `data-tip` (and the same text is the button's accessible name), which
// lets them show quickly and carry the shortcut.

export type IconName =
  | "new-project"
  | "open"
  | "recent"
  | "save-skill"
  | "undo"
  | "redo"
  | "save"
  | "autosave"
  | "fit"
  | "drilldown"
  | "canvas"
  | "add-table"
  | "add-group"
  | "arrange"
  | "sync"
  | "print"
  | "terminal"
  | "problems"
  | "storage-single"
  | "storage-split"
  | "theme-system"
  | "theme-light"
  | "theme-dark"
  | "collapse-group"
  | "expand-group"
  | "hide-group"
  | "hidden-list"
  | "comment-popup"
  | "comment-popup-off"
  | "expand-editor"
  | "export-dbml";

// SVG shapes for a 24 x 24 viewBox, stroked (no fill).
const SHAPES: Record<IconName, string> = {
  "new-project":
    '<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/><path d="M12 10.5v5M9.5 13h5"/>',
  open: '<path d="M3 18V7a2 2 0 0 1 2-2h4l2 2h6a2 2 0 0 1 2 2v2"/><path d="M3 18l2.4-7.5a1 1 0 0 1 1-.7H22l-2.5 8.2a1 1 0 0 1-1 .7H4a1 1 0 0 1-1-.7z"/>',
  recent: '<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/>',
  "save-skill": '<rect x="4" y="4" width="16" height="16" rx="2"/><path d="M9 10l-2 2 2 2"/><path d="M15 10l2 2-2 2"/><path d="M13 9.5l-2 5"/>',
  undo: '<path d="M9 14 4 9l5-5"/><path d="M4 9h10a6 6 0 0 1 0 12h-3"/>',
  redo: '<path d="m15 14 5-5-5-5"/><path d="M20 9H10a6 6 0 0 0 0 12h3"/>',
  save: '<path d="M5 3h11l4 4v13a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z"/><path d="M8 3v5h8V3"/><path d="M7 21v-7h10v7"/>',
  autosave: '<path d="M20 12a8 8 0 0 1-14 5.3"/><path d="M4 12a8 8 0 0 1 14-5.3"/><path d="M18 3v4h-4"/><path d="M6 21v-4h4"/>',
  fit: '<path d="M4 9V5a1 1 0 0 1 1-1h4"/><path d="M15 4h4a1 1 0 0 1 1 1v4"/><path d="M20 15v4a1 1 0 0 1-1 1h-4"/><path d="M9 20H5a1 1 0 0 1-1-1v-4"/>',
  drilldown: '<path d="M4 6h16"/><path d="M8 12h12"/><path d="M12 18h8"/>',
  canvas: '<rect x="4" y="4" width="6.5" height="6.5" rx="1"/><rect x="13.5" y="4" width="6.5" height="6.5" rx="1"/><rect x="4" y="13.5" width="6.5" height="6.5" rx="1"/><rect x="13.5" y="13.5" width="6.5" height="6.5" rx="1"/>',
  "add-table":
    '<rect x="3" y="6" width="14" height="14" rx="1.5"/><path d="M3 11h14"/><path d="M3 15.5h14"/><path d="M19.5 3v5M17 5.5h5"/>',
  "add-group":
    '<rect x="3" y="3" width="18" height="18" rx="2.5" stroke-dasharray="3.2 3"/><path d="M12 8v8M8 12h8"/>',
  arrange:
    '<circle cx="5.5" cy="6" r="2.2"/><circle cx="18.5" cy="6" r="2.2"/><circle cx="12" cy="18" r="2.2"/><path d="M7.7 6h8.6"/><path d="M6.6 8l4.2 8"/><path d="M17.4 8l-4.2 8"/>',
  sync: '<path d="M8 20V5"/><path d="m4.5 8.5 3.5-3.5 3.5 3.5"/><path d="M16 4v15"/><path d="m12.5 15.5 3.5 3.5 3.5-3.5"/>',
  print:
    '<path d="M7 8V3h10v5"/><path d="M7 17H5a1 1 0 0 1-1-1v-6a2 2 0 0 1 2-2h12a2 2 0 0 1 2 2v6a1 1 0 0 1-1 1h-2"/><path d="M7 14h10v7H7z"/>',
  terminal: '<rect x="3" y="4" width="18" height="16" rx="2"/><path d="m7 9 3 3-3 3"/><path d="M13 15h4"/>',
  problems: '<path d="M12 3.5 22 20.5H2z"/><path d="M12 10v4.5"/><path d="M12 17.6h.01"/>',
  "storage-single": '<path d="M6 3h9l4 4v13a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z"/><path d="M14 3v5h5"/><path d="M8.5 13h7M8.5 16.5h7"/>',
  "storage-split": '<path d="M4 4h8l3 3v4H4z"/><path d="M4 14h6v6H4z"/><path d="M13 14h7v6h-7z"/><path d="M8 11v3M16 11v3"/>',
  "theme-system": '<rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8"/><path d="M12 16v4"/>',
  "theme-light":
    '<circle cx="12" cy="12" r="4"/><path d="M12 3v2M12 19v2M3 12h2M19 12h2M5.6 5.6 7 7M17 17l1.4 1.4M5.6 18.4 7 17M17 7l1.4-1.4"/>',
  "collapse-group":
    '<rect x="3" y="3" width="18" height="18" rx="2.5"/><path d="m8 10 4 4 4-4"/><path d="M8 6.5h8"/>',
  "expand-group":
    '<rect x="3" y="3" width="18" height="18" rx="2.5"/><path d="m8 14 4-4 4 4"/><path d="M8 17.5h8"/>',
  "hide-group":
    '<path d="M3 12s3.5-6.5 9-6.5S21 12 21 12s-3.5 6.5-9 6.5S3 12 3 12z"/><circle cx="12" cy="12" r="2.8"/><path d="m4 20 16-16"/>',
  "hidden-list":
    '<path d="M4 6h16M4 12h10M4 18h7"/><path d="M17.5 14.5l3.5 3.5-3.5 3.5" transform="translate(-1 -2)"/>',
  "comment-popup":
    '<path d="M4 5a1 1 0 0 1 1-1h14a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1h-8l-5 4v-4H5a1 1 0 0 1-1-1z"/><path d="M8 8.5h8M8 12h5"/>',
  "comment-popup-off":
    '<path d="M4 5a1 1 0 0 1 1-1h14a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1h-8l-5 4v-4H5a1 1 0 0 1-1-1z"/><path d="m3 3 18 18"/>',
  "expand-editor":
    '<path d="M14 4h6v6"/><path d="M10 20H4v-6"/><path d="m20 4-7 7"/><path d="m4 20 7-7"/>',
  "export-dbml":
    '<ellipse cx="10" cy="5.5" rx="6" ry="2.5"/><path d="M4 5.5v8c0 1.4 2.7 2.5 6 2.5"/><path d="M16 5.5v3"/><path d="M4 9.5c0 1.4 2.7 2.5 6 2.5"/><path d="M14 18h7M18 14.5 21.5 18 18 21.5"/>',
  "theme-dark": '<path d="M20 14.5A8 8 0 1 1 9.5 4a6.2 6.2 0 0 0 10.5 10.5z"/>',
};

/** The drawn icon, as markup (the icon names are our own, never user text). */
export function iconSvg(name: IconName): string {
  return `<svg class="ico" viewBox="0 0 24 24" width="18" height="18" aria-hidden="true" focusable="false" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">${SHAPES[name]}</svg>`;
}

/** Draw `name` in `el`, replacing its icon (or adding one in front of other content). */
export function setIcon(el: Element, name: IconName): void {
  el.querySelector(":scope > svg.ico")?.remove();
  el.insertAdjacentHTML("afterbegin", iconSvg(name));
  el.setAttribute("data-icon", name);
}

/** The tooltip text; it is also the control's accessible name. */
export function setTip(el: Element, text: string): void {
  el.setAttribute("data-tip", text);
  el.setAttribute("aria-label", text);
}

/** Draw every icon the page names and give each its accessible name. */
export function initToolbar(doc: ParentNode = document): void {
  for (const el of doc.querySelectorAll("[data-icon]")) {
    setIcon(el, el.getAttribute("data-icon") as IconName);
    const tip = el.getAttribute("data-tip");
    if (tip) setTip(el, tip);
  }
}

/** The storage button shows how the Project is stored and says what a click does. */
export function storageButton(storage: string | null): { icon: IconName; tip: string; disabled: boolean } {
  if (storage === "split") {
    return { icon: "storage-split", tip: "Storage: a file per Group (click to merge into one file)", disabled: false };
  }
  if (storage === "single") {
    return { icon: "storage-single", tip: "Storage: one file (click to split into a file per Group)", disabled: false };
  }
  return { icon: "storage-single", tip: "Storage (no Project open)", disabled: true };
}

export type ThemeChoice = "system" | "light" | "dark";

/** The theme button shows the current choice and says what a click does next. */
export function themeButton(choice: ThemeChoice, next: ThemeChoice): { icon: IconName; tip: string } {
  const icon = choice === "system" ? "theme-system" : choice === "light" ? "theme-light" : "theme-dark";
  const name = (c: ThemeChoice) => (c === "system" ? "follow the system" : c);
  return { icon, tip: `Theme: ${name(choice)} (click for ${name(next)})` };
}

export interface ProblemsButton {
  /** `none` when there is nothing to flag, else the worse of the two. */
  state: "idle" | "none" | "warning" | "error";
  tip: string;
  errors: string;
  warnings: string;
}

/** What the problems button shows for the Project's counts (`null`: no Project open). */
export function problemsButton(counts: { errors: number; warnings: number } | null): ProblemsButton {
  if (!counts) return { state: "idle", tip: "Problems (no Project open)", errors: "", warnings: "" };
  const plural = (n: number, w: string) => `${n} ${w}${n === 1 ? "" : "s"}`;
  const { errors, warnings } = counts;
  if (errors === 0 && warnings === 0) return { state: "none", tip: "Problems: none", errors: "", warnings: "" };
  return {
    state: errors > 0 ? "error" : "warning",
    tip: `Problems: ${plural(errors, "error")}, ${plural(warnings, "warning")}`,
    errors: errors > 0 ? String(errors) : "",
    warnings: warnings > 0 ? String(warnings) : "",
  };
}

/** Show `counts` on the problems button: icon colour, count badges and tooltip. */
export function showProblems(btn: HTMLElement, counts: { errors: number; warnings: number } | null): void {
  const p = problemsButton(counts);
  btn.dataset.state = p.state;
  (btn as HTMLButtonElement).disabled = p.state === "idle";
  setTip(btn, p.tip);
  for (const [cls, text] of [
    ["err", p.errors],
    ["warn", p.warnings],
  ] as const) {
    const badge = btn.querySelector<HTMLElement>(`.badge.${cls}`);
    if (!badge) continue;
    badge.textContent = text;
    badge.hidden = text === "";
  }
}
