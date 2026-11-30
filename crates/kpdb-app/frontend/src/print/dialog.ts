// The Print dialog (#51): scope, paper, scale and theme choices with the page
// count and warnings shown live, a preview of the first pages, and a Print
// button that hands the pages to the system print dialog (which also saves
// PDF). The maths is in tiling.ts, scope.ts and plan.ts, the drawing in
// pages.ts; this file is only the DOM around them.
import "./dialog.css";
import type { GroupNode } from "../generated/GroupNode";
import type { ProjectSummary } from "../generated/ProjectSummary";
import type { Scene } from "../generated/Scene";
import type { ThemeName } from "../generated/ThemeName";
import { renderPages, type FieldSource, type PrintPage } from "./pages";
import { planPrint, sceneTheme, type PrintOptions, type PrintPlan, type PrintTheme } from "./plan";
import { scopeScene, type PrintScope } from "./scope";
import { PRINT_CSS, pageSizeRule } from "./style";
import { suggestedScale, type Orientation, type Paper, type PrintDetail } from "./tiling";

export interface PrintDeps {
  scene(theme: ThemeName): Promise<Scene>;
  tableFields: FieldSource;
  summary(): ProjectSummary | null;
  /** The Group selected on the canvas, if the selection is a Group. */
  selectedGroup(): string | null;
  say(text: string, isError?: boolean): void;
}

const PREVIEW_PAGES = 4; // the overview and the first tiles
const PREVIEW_W = 230;

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  props: Partial<HTMLElementTagNameMap[K]> & { className?: string } = {},
  ...kids: (Node | string)[]
): HTMLElementTagNameMap[K] {
  const e = Object.assign(document.createElement(tag), props);
  e.append(...kids);
  return e;
}

function flatten(groups: GroupNode[], depth = 0): { id: string; label: string }[] {
  return groups.flatMap((g) => [
    { id: g.id, label: " ".repeat(depth) + g.display_name },
    ...flatten(g.children, depth + 1),
  ]);
}

function select(options: [string, string][], value: string): HTMLSelectElement {
  const s = el("select");
  for (const [v, t] of options) s.append(el("option", { value: v, textContent: t }));
  s.value = value;
  return s;
}

export function initPrint(deps: PrintDeps): { open(): void } {
  document.head.append(el("style", { id: "kpdb-print-css", textContent: PRINT_CSS }));
  const pageRule = el("style", { id: "kpdb-print-page" });
  document.head.append(pageRule);

  const state = {
    scope: "" as string, // "" = whole Project, else a Group Id
    paper: "A4" as Paper,
    orientation: "portrait" as Orientation,
    detail: "fields" as PrintDetail,
    scale: suggestedScale("fields"),
    theme: "light" as PrintTheme,
  };
  const scenes: Partial<Record<ThemeName, Scene>> = {};
  let token = 0;

  const scopeSel = select([["", "Whole Project"]], "");
  const paperSel = select([["A4", "A4"], ["A3", "A3"], ["Letter", "Letter"]], state.paper);
  const orientSel = select([["portrait", "Portrait"], ["landscape", "Landscape"]], state.orientation);
  const detailSel = select(
    [["fields", "Tables with Fields"], ["boxes", "Overview: Groups and Table boxes"]],
    state.detail,
  );
  const themeSel = select([["light", "Light (paper-friendly)"], ["greyscale", "Greyscale (black-and-white printer)"], ["dark", "Dark (as on screen)"]], state.theme);
  const scaleIn = el("input", { type: "number", min: "2", max: "400", step: "1" });
  const suggest = el("button", { type: "button", className: "print-suggest", textContent: "Suggested" });
  suggest.title = "The scale at which the smallest printed text is 10 pt";
  const info = el("div", { className: "print-info", role: "status" });
  const warns = el("ul", { className: "print-warnings" });
  const preview = el("div", { className: "print-preview" });
  const printBtn = el("button", { type: "button", className: "primary", textContent: "Print…" });
  const closeBtn = el("button", { type: "button", textContent: "Close" });
  const row = (label: string, ...c: HTMLElement[]) => el("label", {}, el("span", { textContent: label }), ...c);

  const dlg = el(
    "dialog",
    { id: "print-dialog" },
    el("h2", { textContent: "Print" }),
    el(
      "div",
      { className: "print-form" },
      row("Print", scopeSel),
      row("Paper", paperSel),
      row("Orientation", orientSel),
      row("Detail", detailSel),
      row("Scale %", el("span", { className: "print-scale" }, scaleIn, suggest)),
      row("Colours", themeSel),
    ),
    info,
    warns,
    preview,
    el("p", { className: "print-note", textContent: "Pages overlap so they can be taped together; the overview page shows the order. “Print…” opens the system print dialog, where you can also save as PDF." }),
    el("div", { className: "print-buttons" }, closeBtn, printBtn),
  );
  document.body.append(dlg);

  function options(): PrintOptions {
    return { paper: state.paper, orientation: state.orientation, scale: state.scale, theme: state.theme };
  }

  async function sceneFor(theme: PrintTheme): Promise<Scene> {
    // the canvas colours are mixed per theme in the core, so ask for the one printed
    const key = sceneTheme(theme);
    return (scenes[key] ??= await deps.scene(key));
  }

  async function current(): Promise<{ scope: PrintScope; plan: PrintPlan }> {
    const scope = scopeScene(await sceneFor(state.theme), state.scope || null);
    return { scope, plan: planPrint(scope, options()) };
  }

  let timer: ReturnType<typeof setTimeout> | undefined;
  function refresh() {
    clearTimeout(timer);
    timer = setTimeout(() => void update(), 120);
  }

  async function update() {
    const mine = ++token;
    try {
      const { scope, plan } = await current();
      if (mine !== token) return;
      const tiles = plan.numbering.pages.length;
      info.textContent = `${plan.pageCount} sheets: 1 overview + ${tiles} page${tiles === 1 ? "" : "s"} (${plan.grid.cols} columns × ${plan.grid.rows} rows), ${scope.tables} Tables.`;
      info.classList.toggle("big", plan.warnings.some((w) => w.code === "KP1710"));
      warns.replaceChildren(...plan.warnings.map((w) => el("li", { textContent: `${w.code}: ${w.message}` })));
      printBtn.disabled = scope.scene.nodes.length === 0;
      const pages = await renderPages(
        scope,
        plan,
        options(),
        deps.tableFields,
        scopeTitle(),
        undefined,
        PREVIEW_PAGES,
      );
      if (mine !== token) return;
      preview.replaceChildren(...pages.map(thumb));
    } catch (e) {
      info.textContent = `Could not prepare the print: ${String(e)}`;
    }
  }

  function thumb(p: PrintPage): HTMLElement {
    const w = p.html.match(/width:(\d+)px;height:(\d+)px/);
    const pw = Number(w?.[1] ?? 800);
    const ph = Number(w?.[2] ?? 1100);
    const k = PREVIEW_W / pw;
    const t = el("div", { className: "thumb" });
    t.style.width = `${PREVIEW_W}px`;
    t.style.height = `${ph * k}px`;
    const inner = el("div");
    inner.style.transform = `scale(${k})`;
    inner.style.transformOrigin = "0 0";
    inner.innerHTML = p.html;
    t.append(inner, el("div", { className: "cap", textContent: p.page === null ? "Overview" : `Page ${p.page}` }));
    return t;
  }

  function scopeTitle(): string {
    const s = deps.summary();
    const name = s?.name ?? "Project";
    if (!state.scope) return name;
    const g = flatten(s?.groups ?? []).find((x) => x.id === state.scope);
    return `${name} - ${g?.label.trim() ?? state.scope}`;
  }

  async function print() {
    printBtn.disabled = true;
    try {
      const { scope, plan } = await current();
      const pages = await renderPages(scope, plan, options(), deps.tableFields, scopeTitle(), (done, total) => {
        info.textContent = `Preparing page ${done} of ${total}…`;
      });
      pageRule.textContent = pageSizeRule(state.paper, state.orientation);
      const root = el("div", { className: "print-root" });
      root.innerHTML = pages.map((p) => p.html).join("");
      document.body.append(root);
      const cleanup = () => {
        root.remove();
        pageRule.textContent = "";
        window.removeEventListener("afterprint", cleanup);
      };
      window.addEventListener("afterprint", cleanup);
      dlg.close(); // the system dialog opens over a plain window
      window.print();
    } catch (e) {
      deps.say(`Printing failed: ${String(e)}`, true);
    } finally {
      printBtn.disabled = false;
    }
  }

  const sync = () => {
    scaleIn.value = String(Math.round(state.scale * 100));
  };
  scopeSel.onchange = () => ((state.scope = scopeSel.value), refresh());
  paperSel.onchange = () => ((state.paper = paperSel.value as Paper), refresh());
  orientSel.onchange = () => ((state.orientation = orientSel.value as Orientation), refresh());
  detailSel.onchange = () => {
    state.detail = detailSel.value as PrintDetail;
    state.scale = suggestedScale(state.detail);
    sync();
    refresh();
  };
  themeSel.onchange = () => ((state.theme = themeSel.value as PrintTheme), refresh());
  scaleIn.oninput = () => {
    const v = Number(scaleIn.value);
    if (v >= 2 && v <= 400) {
      state.scale = v / 100;
      refresh();
    }
  };
  suggest.onclick = () => {
    state.scale = suggestedScale(state.detail);
    sync();
    refresh();
  };
  closeBtn.onclick = () => dlg.close();
  printBtn.onclick = () => void print();

  function open() {
    const summary = deps.summary();
    if (!summary) {
      deps.say("Open a Project first.", true);
      return;
    }
    delete scenes.light;
    delete scenes.dark;
    scopeSel.replaceChildren(
      el("option", { value: "", textContent: "Whole Project" }),
      ...flatten(summary.groups).map((g) => el("option", { value: g.id, textContent: g.label })),
    );
    const sel = deps.selectedGroup();
    state.scope = sel && [...scopeSel.options].some((o) => o.value === sel) ? sel : "";
    scopeSel.value = state.scope;
    sync();
    preview.replaceChildren();
    info.textContent = "Working out the pages…";
    dlg.showModal();
    refresh();
  }

  // the button lives in the toolbar markup (icon and tooltip included); a page without one gets a plain one
  let toolbarButton = document.getElementById("print");
  if (!toolbarButton) {
    toolbarButton = el("button", { id: "print", type: "button", textContent: "Print…", title: "Print tiled pages (Ctrl+P)" });
    document.getElementById("theme")?.before(toolbarButton);
  }
  toolbarButton.onclick = open;
  window.addEventListener("keydown", (e) => {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "p") {
      e.preventDefault();
      open();
    }
  });
  return { open };
}
