// The review panel: DOM glue over `PlanFlow`. The list of changes is
// virtualised (see list.ts) so a Plan of about 5,000 tables stays
// responsive; filtering and bulk accept are done by `PlanModel`.
import type { DiagnosticDto } from "../generated/DiagnosticDto";
import type { ManifestSections } from "../generated/ManifestSections";
import type { PlanRequest } from "../generated/PlanRequest";
import type { PlanRow } from "../generated/PlanRow";
import type { PlanView } from "../generated/PlanView";
import { PlanFlow, type FlowState, type PlansApi } from "./flow";
import { VirtualList } from "./list";
import type { PlanModel } from "./model";

export interface PanelOptions {
  say(text: string, isError?: boolean): void;
  /** The Sources and Targets to offer in the run form. */
  sections?: () => Promise<ManifestSections>;
  /** Called after a Plan was applied (the app refreshes its view). */
  applied?: () => void;
}

const ROW_HEIGHT = 26;

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  cls = "",
  text = "",
): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text) e.textContent = text;
  return e;
}

function button(cls: string, text: string, on: () => void): HTMLButtonElement {
  const b = el("button", cls, text);
  b.type = "button";
  b.addEventListener("click", on);
  return b;
}

function diagnostics(list: DiagnosticDto[], title: string): HTMLElement {
  const box = el("details", "report");
  box.appendChild(el("summary", "", `${title} (${list.length})`));
  const ul = el("ul");
  for (const d of list.slice(0, 500)) {
    const li = el("li", d.severity === "error" ? "err" : "warn", `${d.code}: ${d.message}`);
    ul.appendChild(li);
  }
  if (list.length > 500) ul.appendChild(el("li", "", `… and ${list.length - 500} more`));
  box.appendChild(ul);
  return box;
}

export class PlanPanel {
  readonly flow: PlanFlow;
  private reviewKey: unknown = null;
  private list: VirtualList<PlanRow> | null = null;
  private summaryEl: HTMLElement | null = null;
  private sections: ManifestSections | null = null;

  constructor(
    private host: HTMLElement,
    api: PlansApi,
    private opts: PanelOptions,
  ) {
    this.flow = new PlanFlow(api, (s) => this.render(s));
    this.render(this.flow.state);
    void this.loadSections();
  }

  /** Reload the Sources and Targets offered by the run form. */
  async loadSections(): Promise<void> {
    if (!this.opts.sections) return;
    try {
      this.sections = await this.opts.sections();
    } catch {
      this.sections = null;
    }
    if (this.flow.state.kind === "idle") this.render(this.flow.state);
  }

  private render(s: FlowState): void {
    if (s.kind !== "reviewing") {
      this.reviewKey = null;
      this.list = null;
    }
    switch (s.kind) {
      case "idle":
        return this.renderIdle();
      case "confirm_run_code":
        return this.renderConfirm(s);
      case "running":
        return this.renderRunning(s);
      case "reviewing":
        return this.renderReviewing(s.view, s.model);
      case "applying":
        return this.show(el("p", "busy", "Applying the Plan…"));
      case "applied":
        return this.renderApplied(s);
      case "failed":
        return this.renderFailed(s);
      case "cancelled":
        return this.renderCancelled();
    }
  }

  private show(...nodes: HTMLElement[]): void {
    this.host.replaceChildren(...nodes);
  }

  // ---- idle: pick what to run -------------------------------------------

  private renderIdle(): void {
    const form = el("div", "run-form");
    form.appendChild(el("h3", "", "Import or sync"));
    const sec = this.sections;
    if (!sec || (sec.sources.length === 0 && sec.targets.length === 0)) {
      form.appendChild(
        el("p", "hint", "Add a Source (to import) or a Target (to sync) under Project sections first."),
      );
      return this.show(form);
    }
    const pick = el("select", "run-pick");
    for (const s of sec.sources) {
      const o = el("option", "", `Import: ${s.name} (${s.kind}, ${s.dialect})`);
      o.value = `import:${s.name}:${s.kind}`;
      pick.appendChild(o);
    }
    for (const t of sec.targets.filter((t) => t.name === "django" || t.name === "ef")) {
      const o = el("option", "", `Sync: ${t.name}`);
      o.value = `sync:${t.name}:`;
      pick.appendChild(o);
    }
    form.appendChild(pick);

    const path = el("input", "run-path");
    path.placeholder = "code folder (sync; relative to the Project)";
    form.appendChild(path);

    const runCode = el("label", "run-code-opt");
    const box = el("input");
    box.type = "checkbox";
    runCode.append(box, " Run my project's code instead of reading it (sqlmigrate / EF tools)…");
    form.appendChild(runCode);

    const refresh = () => {
      const [kind, , srcKind] = pick.value.split(":");
      path.hidden = kind !== "sync";
      runCode.hidden = !(kind === "import" && (srcKind === "django" || srcKind === "ef"));
    };
    pick.addEventListener("change", refresh);
    refresh();

    form.appendChild(
      button("b-start", "Plan…", () => {
        const [kind, name, srcKind] = pick.value.split(":");
        const req: PlanRequest = {
          kind,
          name,
          path: kind === "sync" && path.value ? path.value : null,
          allow_delete: false,
          run_code: box.checked && !runCode.hidden ? (srcKind === "ef" ? "ef_tools" : "sqlmigrate") : null,
          confirmed_run_code: false,
          python: null,
          batch_size: null,
        };
        void this.flow.start(req);
      }),
    );
    form.appendChild(el("p", "hint", "Nothing is written until you review the Plan and apply it."));
    this.show(form);
  }

  // ---- running ----------------------------------------------------------

  private renderConfirm(s: Extract<FlowState, { kind: "confirm_run_code" }>): void {
    const box = el("div", "confirm");
    box.appendChild(el("h3", "", "This runs your project's code"));
    box.appendChild(el("p", "warning", s.warning));
    const label = el("label");
    const tick = el("input", "c-understand");
    tick.type = "checkbox";
    label.append(tick, " I understand and want to run it");
    box.appendChild(label);
    const go = button("b-run-code", "Run it", () => void this.flow.confirmRunCode());
    go.disabled = true;
    tick.addEventListener("change", () => {
      go.disabled = !tick.checked;
    });
    box.append(go, button("b-decline", "Do not run", () => this.flow.declineRunCode()));
    this.show(box);
  }

  private renderRunning(s: Extract<FlowState, { kind: "running" }>): void {
    const box = el("div", "running");
    box.appendChild(el("h3", "", "Working in the background…"));
    const bar = el("progress");
    if (s.total > 0) {
      bar.max = s.total;
      bar.value = s.done;
    }
    box.append(bar, el("p", "msg", s.message));
    box.appendChild(button("b-cancel", "Cancel", () => void this.flow.cancel()));
    box.appendChild(el("p", "hint", "Cancelling changes nothing."));
    this.show(box);
  }

  private renderCancelled(): void {
    const box = el("div", "cancelled");
    box.appendChild(el("p", "", "Cancelled; nothing was changed."));
    box.appendChild(button("b-back", "Back", () => this.reset()));
    this.show(box);
  }

  private renderFailed(s: Extract<FlowState, { kind: "failed" }>): void {
    const box = el("div", "failed");
    box.appendChild(el("h3", "", "That did not work"));
    box.appendChild(diagnostics(s.errors, "Errors"));
    (box.querySelector("details") as HTMLDetailsElement).open = true;
    box.appendChild(button("b-back", "Back", () => this.reset()));
    this.show(box);
  }

  private renderApplied(s: Extract<FlowState, { kind: "applied" }>): void {
    const box = el("div", "applied");
    box.appendChild(el("h3", "", "Applied"));
    box.appendChild(el("p", "", s.result.message));
    box.appendChild(el("p", "restore", `Restore point: ${s.result.restore.dir}`));
    box.appendChild(
      el(
        "p",
        "hint",
        `It holds ${s.result.restore.files.length} file(s): the Project files as they were on disk, plus the code files a sync rewrote. To undo, use git.`,
      ),
    );
    if (s.result.diagnostics.length > 0) box.appendChild(diagnostics(s.result.diagnostics, "Notes"));
    box.appendChild(button("b-done", "Close", () => this.reset()));
    this.show(box);
    this.opts.applied?.();
  }

  private reset(): void {
    this.flow.state = { kind: "idle" };
    this.render(this.flow.state);
    void this.loadSections();
  }

  // ---- reviewing --------------------------------------------------------

  private renderReviewing(view: PlanView, model: PlanModel): void {
    if (this.reviewKey !== view) {
      this.reviewKey = view;
      this.buildReview(view, model);
    }
    this.updateReview(view, model);
  }

  private buildReview(view: PlanView, model: PlanModel): void {
    const root = el("div", "review");
    root.appendChild(
      el("h3", "", `${view.kind === "sync" ? "Sync" : "Import"} ${view.name}${view.dialect ? ` (${view.dialect})` : ""}`),
    );
    if (view.ran_project_code) {
      root.appendChild(el("p", "warning", "This Plan came from running your project's code."));
    }
    const question = el("div", "question-host");
    root.appendChild(question);
    if (this.flow.error.length) root.appendChild(diagnostics(this.flow.error, "Not applied"));

    const filters = el("div", "filters");
    const group = el("select", "f-group");
    const all = el("option", "", "All Groups");
    all.value = "";
    group.appendChild(all);
    for (const g of model.groups()) {
      const o = el("option", "", g);
      o.value = g;
      group.appendChild(o);
    }
    const kind = el("select", "f-kind");
    const allK = el("option", "", "All kinds");
    allK.value = "";
    kind.appendChild(allK);
    for (const k of model.kinds()) {
      const o = el("option", "", k);
      o.value = k;
      kind.appendChild(o);
    }
    const text = el("input", "f-text");
    text.type = "search";
    text.placeholder = "Filter by name…";
    const apply = () => {
      model.setFilter({ group: group.value || null, kind: kind.value || null, text: text.value });
      this.updateReview(view, model);
    };
    group.addEventListener("change", apply);
    kind.addEventListener("change", apply);
    text.addEventListener("input", apply);
    filters.append(group, kind, text);
    if (view.partial_apply) {
      filters.append(
        button("b-accept", "Accept shown", () => {
          model.acceptVisible();
          this.updateReview(view, model);
        }),
        button("b-reject", "Leave out shown", () => {
          model.rejectVisible();
          this.updateReview(view, model);
        }),
      );
    }
    root.appendChild(filters);

    this.summaryEl = el("div", "counts");
    root.appendChild(this.summaryEl);

    const listHost = el("div", "plan-list");
    root.appendChild(listHost);
    this.list = new VirtualList<PlanRow>(listHost, {
      rowHeight: ROW_HEIGHT,
      viewportHeight: () => listHost.clientHeight || 320,
      render: (row, rowEl) => {
        rowEl.className = `vrow ${row.side} ${row.change}`;
        rowEl.replaceChildren();
        const cb = el("input");
        cb.type = "checkbox";
        cb.checked = model.isAccepted(row);
        cb.disabled = !row.selectable || !view.partial_apply;
        cb.addEventListener("change", () => {
          model.toggle(row.index);
          this.updateReview(view, model);
        });
        rowEl.append(cb, el("span", `kind k-${row.object_kind}`, row.object_kind), el("span", "summary", row.summary));
        if (row.group) rowEl.appendChild(el("span", "grp", row.group));
      },
    });
    this.list.setItems(model.visible());

    if (view.diagnostics.length > 0) root.appendChild(diagnostics(view.diagnostics, "Report"));

    const foot = el("div", "foot");
    foot.appendChild(
      el(
        "p",
        "hint",
        "Applying first saves a restore point of the files it may change, then makes the changes as one undo step. To revert later, use git.",
      ),
    );
    const applyBtn = button("b-apply", "Apply", () => void this.flow.apply());
    foot.append(applyBtn, button("b-discard", "Discard Plan", () => this.reset()));
    root.appendChild(foot);
    this.show(root);
  }

  private updateReview(view: PlanView, model: PlanModel): void {
    const c = model.counts();
    if (this.summaryEl) {
      this.summaryEl.textContent = `${c.accepted} of ${c.total} accepted · ${c.visible} shown`;
    }
    const applyBtn = this.host.querySelector<HTMLButtonElement>(".b-apply");
    if (applyBtn) {
      const n = view.partial_apply ? c.accepted : view.rows.length;
      applyBtn.textContent = `Apply ${n} change${n === 1 ? "" : "s"}`;
      applyBtn.disabled = view.partial_apply && c.accepted === 0 && view.rows.length > 0;
    }
    this.list?.setItems(model.visible());
    this.renderQuestion(view);
  }

  private renderQuestion(view: PlanView): void {
    const host = this.host.querySelector<HTMLElement>(".question-host");
    if (!host) return;
    host.replaceChildren();
    const q = this.flow.question();
    if (!q) return;
    const box = el("div", "question");
    if (q.kind === "rename") {
      const r = q.rename;
      box.appendChild(
        el("p", "", `\`${r.id}\` (${r.from}) is gone and ${r.to} is new (${r.similarity}% alike). Same table, renamed?`),
      );
      box.append(
        button("q-yes", "Yes, keep its Id", () => void this.flow.answerRename(true)),
        button("q-no", "No, it is new", () => void this.flow.answerRename(false)),
      );
    } else {
      const c = q.conflict;
      const sync = view.kind === "sync";
      box.appendChild(el("p", "", c.message));
      box.appendChild(
        el(
          "p",
          "values",
          `Project: ${c.project ?? "(none)"} · ${sync ? "Code" : "Source"}: ${c.source ?? "(none)"} · before: ${c.base ?? "(none)"}`,
        ),
      );
      box.append(
        button("q-project", "Keep the Project's", () => void this.flow.resolve(c.key, "project")),
        button("q-source", sync ? "Take the code's" : "Take the Source's", () =>
          void this.flow.resolve(c.key, sync ? "code" : "source"),
        ),
      );
      const left = view.conflicts.length - 1;
      if (left > 0) box.appendChild(el("span", "hint", ` ${left} more after this`));
    }
    host.appendChild(box);
  }
}
