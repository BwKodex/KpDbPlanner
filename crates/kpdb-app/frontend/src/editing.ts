// Wires the editing UI to the page: inspector, undo and redo, save with its
// unsaved indicator, autosave, the problems panel and the add buttons. The
// Project stays in the Rust core (ADR 0005): this only sends commands and
// re-reads what the core says changed.
import type { ChangeEvent } from "./generated/ChangeEvent";
import type { DiagnosticDto } from "./generated/DiagnosticDto";
import type { GroupNode } from "./generated/GroupNode";
import type { Inspector } from "./generated/Inspector";
import type { ProjectSummary } from "./generated/ProjectSummary";
import type { Status } from "./generated/Status";
import { confirmDialog } from "./inspector/dialog";
import { h } from "./inspector/dom";
import { InspectorModel, type InspectorReadApi } from "./inspector/model";
import { describeError, InspectorPanel, type InspectorApi, type InspectorContext } from "./inspector/panel";
import { knownIds, renderProblems } from "./problems";
import { Autosave, saveWithConfirmation, type SaveApi } from "./saveflow";
import { isTextTarget, shortcutAction } from "./shortcuts";
import { setTip, showProblems } from "./toolbar";

export type EditingApi = InspectorApi &
  InspectorReadApi &
  SaveApi & {
    undo(): Promise<ChangeEvent>;
    redo(): Promise<ChangeEvent>;
    diagnostics(): Promise<DiagnosticDto[]>;
    getSetting(key: string): Promise<unknown>;
    setSetting(key: string, value: unknown): Promise<void>;
  };

export interface EditingDeps {
  api: EditingApi;
  getState: () => { summary: ProjectSummary | null; status: Status | null };
  report: (message: string, isError?: boolean) => void;
  /** Highlight an Object on the canvas (Groups are not highlighted). */
  selectOnCanvas: (id: string | null) => void;
  /** Bring an Object into view on the canvas. */
  reveal: (id: string) => void;
  doc?: Document;
}

/** The app setting that turns autosave on (stored per user, not per Project). */
export const AUTOSAVE_SETTING = "autosave";

function flattenGroups(groups: GroupNode[], depth = 0): { id: string; label: string }[] {
  return groups.flatMap((g) => [
    { id: g.id, label: `${"  ".repeat(depth)}${g.display_name}` },
    ...flattenGroups(g.children, depth + 1),
  ]);
}

export class Editing {
  readonly autosave: Autosave;
  private panel: InspectorPanel;
  private model: InspectorModel;
  private doc: Document;
  private shownInspector: Inspector | null = null;
  private problemsOpen = false;

  constructor(private deps: EditingDeps) {
    const doc = (this.doc = deps.doc ?? document);
    const { api } = deps;
    this.autosave = new Autosave(
      () => api.save(),
      1500,
      (e) => deps.report(`Autosave failed: ${describeError(e)}`, true),
    );
    const details = this.el("details");
    this.panel = new InspectorPanel(details, api, {
      context: () => this.context(),
      report: (m) => deps.report(m, true),
    });
    this.model = new InspectorModel(
      api,
      (insp) => {
        this.shownInspector = insp;
        details.hidden = insp === null;
        this.panel.show(insp);
      },
      () => deps.selectOnCanvas(null),
    );
    this.el("undo").addEventListener("click", () => this.run(api.undo()));
    this.el("redo").addEventListener("click", () => this.run(api.redo()));
    this.el("save").addEventListener("click", () => this.save());
    this.el("add-table").addEventListener("click", () => this.addTable());
    this.el("add-group").addEventListener("click", () => this.addGroup());
    this.el("problems").addEventListener("click", () => this.toggleProblems());
    this.el<HTMLInputElement>("autosave").addEventListener("change", (e) => {
      const on = (e.target as HTMLInputElement).checked;
      this.autosave.enabled = on;
      this.run(api.setSetting(AUTOSAVE_SETTING, on));
      this.autosave.observe(this.deps.getState().status);
    });
    doc.addEventListener("keydown", (e) => {
      // the terminal keeps every key (Ctrl+S is flow control there)
      if ((e.target as HTMLElement | null)?.closest?.("#terminal-panel")) return;
      const action = shortcutAction({
        key: e.key,
        ctrlKey: e.ctrlKey,
        metaKey: e.metaKey,
        shiftKey: e.shiftKey,
        targetIsText: isTextTarget(e.target),
      });
      if (!action) return;
      e.preventDefault();
      if (action === "save") this.save();
      else this.run(action === "undo" ? api.undo() : api.redo());
    });
  }

  private el<T extends HTMLElement = HTMLElement>(id: string): T {
    return this.doc.getElementById(id) as T;
  }

  private run(p: Promise<unknown>): Promise<void> {
    return p.then(
      () => this.deps.report(""),
      (e) => this.deps.report(describeError(e), true),
    );
  }

  private context(): InspectorContext {
    const s = this.deps.getState().summary;
    return {
      tables: s ? s.objects.filter((o) => o.kind === "table").map((o) => o.id) : [],
      groups: s ? flattenGroups(s.groups) : [],
    };
  }

  /** Read the autosave setting from the app settings (call once at startup). */
  async loadSettings(): Promise<void> {
    const on = (await this.deps.api.getSetting(AUTOSAVE_SETTING)) === true;
    this.autosave.enabled = on;
    this.el<HTMLInputElement>("autosave").checked = on;
  }

  /** Bring the toolbar in line with the core's status (after every change). */
  refresh(): void {
    const { status } = this.deps.getState();
    this.el("dirty").hidden = !status?.dirty;
    this.el<HTMLButtonElement>("save").disabled = !status?.dirty;
    this.el<HTMLButtonElement>("undo").disabled = !status?.can_undo;
    this.el<HTMLButtonElement>("redo").disabled = !status?.can_redo;
    setTip(this.el("save"), status?.dirty ? "Save: there are unsaved changes (Ctrl+S)" : "Save (Ctrl+S)");
    showProblems(this.el("problems"), status ? { errors: status.errors, warnings: status.warnings } : null);
    this.autosave.observe(status);
  }

  async handleChange(ev: ChangeEvent): Promise<void> {
    await this.model.handleChange(ev);
    if (this.problemsOpen) await this.refreshProblems();
  }

  /** Show the Object or Group `id` in the inspector (`null` clears it). */
  async inspect(id: string | null): Promise<void> {
    this.panel.clearError();
    await this.model.inspect(id);
  }

  /** Go to an Object from the problems panel: inspect, highlight, bring into view. */
  async navigate(id: string): Promise<void> {
    await this.inspect(id);
    this.deps.selectOnCanvas(id);
    this.deps.reveal(id);
  }

  private async save(): Promise<void> {
    await this.run(
      saveWithConfirmation(this.deps.api, (files) =>
        confirmDialog({
          title: "Files changed on disk",
          body: h(
            "div",
            {},
            h("p", {}, "These files changed since they were loaded. Saving replaces them with your version:"),
            h("ul", {}, ...files.map((f) => h("li", {}, f))),
          ),
          confirmLabel: "Overwrite",
        }),
      ),
    );
  }

  private async afterAdd(p: Promise<ChangeEvent>): Promise<void> {
    try {
      const ev = await p;
      this.deps.report("");
      const id = ev.changed_ids[0];
      if (id) await this.navigate(id);
    } catch (e) {
      this.deps.report(describeError(e), true);
    }
  }

  private currentGroup(): string | null {
    const i = this.shownInspector;
    if (!i) return null;
    return i.kind === "group" ? i.id : i.group;
  }

  private addTable(): Promise<void> {
    return this.afterAdd(
      this.deps.api.edit({ type: "add_table", group: this.currentGroup(), id: null, db_name: null, display_name: null }),
    );
  }

  private addGroup(): Promise<void> {
    const taken = knownIds(this.deps.getState().summary);
    let n = 1;
    while (taken.has(n === 1 ? "group" : `group_${n}`)) n++;
    const id = n === 1 ? "group" : `group_${n}`;
    return this.afterAdd(this.deps.api.edit({ type: "add_group", id, parent: this.currentGroup(), display_name: null }));
  }

  private async toggleProblems(): Promise<void> {
    this.problemsOpen = !this.problemsOpen;
    this.el("problems-panel").hidden = !this.problemsOpen;
    if (this.problemsOpen) await this.refreshProblems();
  }

  private async refreshProblems(): Promise<void> {
    try {
      const diags = await this.deps.api.diagnostics();
      renderProblems(this.el("problems-panel"), diags, knownIds(this.deps.getState().summary), (id) => void this.navigate(id));
    } catch (e) {
      this.deps.report(describeError(e), true);
    }
  }
}
