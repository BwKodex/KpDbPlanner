// The import/sync flow as a state machine over the Rust commands, with no
// DOM: start a job (after an explicit confirmation when it would run project
// code), follow its progress, review the Plan, answer renames first and then
// conflicts one at a time (each answer re-plans in the core), and apply the
// accepted rows. The panel only draws `state`.
import type { ApplyResult } from "../generated/ApplyResult";
import type { CodeRunWarning } from "../generated/CodeRunWarning";
import type { CommandError } from "../generated/CommandError";
import type { ConflictDto } from "../generated/ConflictDto";
import type { DiagnosticDto } from "../generated/DiagnosticDto";
import type { JobEvent } from "../generated/JobEvent";
import type { JobStatus } from "../generated/JobStatus";
import type { PlanDecision } from "../generated/PlanDecision";
import type { PlanRequest } from "../generated/PlanRequest";
import type { PlanSelection } from "../generated/PlanSelection";
import type { PlanView } from "../generated/PlanView";
import type { RenameDto } from "../generated/RenameDto";
import { PlanModel } from "./model";

export interface PlansApi {
  planStart(request: PlanRequest): Promise<number>;
  jobCancel(job: number): Promise<void>;
  jobStatus(job: number): Promise<JobStatus>;
  planView(): Promise<PlanView>;
  planDecide(decision: PlanDecision): Promise<PlanView>;
  planApply(selection: PlanSelection): Promise<ApplyResult>;
  runCodeWarning(kind: string): Promise<CodeRunWarning>;
  onProgress(fn: (ev: JobEvent) => void): Promise<() => void>;
}

export type FlowState =
  | { kind: "idle" }
  | { kind: "confirm_run_code"; request: PlanRequest; warning: string }
  | { kind: "running"; job: number; done: number; total: number; message: string }
  | { kind: "reviewing"; view: PlanView; model: PlanModel }
  | { kind: "applying" }
  | { kind: "applied"; result: ApplyResult }
  | { kind: "failed"; errors: DiagnosticDto[] }
  | { kind: "cancelled" };

export type Question =
  | { kind: "rename"; rename: RenameDto }
  | { kind: "conflict"; conflict: ConflictDto };

function errorsOf(e: unknown): DiagnosticDto[] {
  const c = e as Partial<CommandError> | undefined;
  if (c && Array.isArray(c.diagnostics)) return c.diagnostics;
  return [{ severity: "error", code: "KP1604", message: String(e), file: null, line: null, id_path: null }];
}

export class PlanFlow {
  state: FlowState = { kind: "idle" };
  /** Why the last apply was refused (the Plan stays open for review). */
  error: DiagnosticDto[] = [];
  private job: number | null = null;
  private terminal = new Map<number, string>();
  private pending: Promise<void> = Promise.resolve();
  private declined = new Set<string>();
  private unlisten: Promise<() => void>;

  constructor(
    private api: PlansApi,
    private changed: (s: FlowState) => void,
  ) {
    this.unlisten = api.onProgress((ev) => this.onEvent(ev));
  }

  dispose(): void {
    void this.unlisten.then((u) => u());
  }

  private set(s: FlowState): void {
    this.state = s;
    this.changed(s);
  }

  /** Resolves when the work started by the last event has finished. */
  async settled(): Promise<void> {
    await this.pending;
  }

  async start(request: PlanRequest): Promise<void> {
    this.declined.clear();
    this.error = [];
    if (request.run_code && !request.confirmed_run_code) {
      // never start without the explicit confirmation: show the warning first
      try {
        const w = await this.api.runCodeWarning(request.run_code);
        this.set({ kind: "confirm_run_code", request, warning: w.warning });
      } catch (e) {
        this.set({ kind: "failed", errors: errorsOf(e) });
      }
      return;
    }
    this.set({ kind: "running", job: 0, done: 0, total: 0, message: "starting" });
    try {
      const job = await this.api.planStart(request);
      this.job = job;
      if (this.state.kind === "running") this.set({ ...this.state, job });
      const early = this.terminal.get(job);
      if (early) this.pending = this.finish(early);
    } catch (e) {
      this.set({ kind: "failed", errors: errorsOf(e) });
    }
  }

  async confirmRunCode(): Promise<void> {
    if (this.state.kind !== "confirm_run_code") return;
    await this.start({ ...this.state.request, confirmed_run_code: true });
  }

  declineRunCode(): void {
    if (this.state.kind === "confirm_run_code") this.set({ kind: "idle" });
  }

  async cancel(): Promise<void> {
    if (this.state.kind === "running" && this.job !== null) await this.api.jobCancel(this.job);
  }

  private onEvent(ev: JobEvent): void {
    if (ev.state !== "running") {
      this.terminal.set(ev.job, ev.state);
      if (ev.job === this.job) this.pending = this.finish(ev.state);
      return;
    }
    if (ev.job === this.job && this.state.kind === "running") {
      this.set({ ...this.state, done: ev.done, total: ev.total, message: ev.message });
    }
  }

  private async finish(state: string): Promise<void> {
    if (state === "cancelled") {
      this.set({ kind: "cancelled" });
    } else if (state === "failed") {
      const s = this.job !== null ? await this.api.jobStatus(this.job) : null;
      this.set({ kind: "failed", errors: s?.errors ?? [] });
    } else if (state === "done") {
      try {
        this.show(await this.api.planView());
      } catch (e) {
        this.set({ kind: "failed", errors: errorsOf(e) });
      }
    }
  }

  private show(view: PlanView): void {
    const model = new PlanModel(view.rows);
    this.set({ kind: "reviewing", view, model });
  }

  /** The next thing to ask: renames first (they change which conflicts exist). */
  question(): Question | null {
    if (this.state.kind !== "reviewing") return null;
    const v = this.state.view;
    const rename = v.renames.find((r) => !this.declined.has(r.id));
    if (rename) return { kind: "rename", rename };
    const conflict = v.conflicts[0];
    return conflict ? { kind: "conflict", conflict } : null;
  }

  private async decide(d: PlanDecision): Promise<void> {
    try {
      this.show(await this.api.planDecide(d));
    } catch (e) {
      this.set({ kind: "failed", errors: errorsOf(e) });
    }
  }

  async answerRename(accept: boolean): Promise<void> {
    const q = this.question();
    if (!q || q.kind !== "rename") return;
    if (!accept) {
      this.declined.add(q.rename.id);
      if (this.state.kind === "reviewing") this.changed(this.state);
      return;
    }
    const { id, to_schema, to_name } = q.rename;
    await this.decide({ renames: [{ id, schema: to_schema, name: to_name }], resolutions: [] });
  }

  /** Settle one conflict: `project`, or `source` (import) / `code` (sync). */
  async resolve(key: string, side: "project" | "source" | "code"): Promise<void> {
    await this.decide({ renames: [], resolutions: [{ key, side }] });
  }

  async apply(): Promise<void> {
    if (this.state.kind !== "reviewing") throw new Error("there is no Plan to apply");
    const { model, view } = this.state;
    const selection = { excluded: view.partial_apply ? model.excludedList() : [] };
    this.error = [];
    this.set({ kind: "applying" });
    try {
      this.set({ kind: "applied", result: await this.api.planApply(selection) });
    } catch (e) {
      // nothing was applied: back to the Plan, with the reason
      this.error = errorsOf(e);
      this.show(view);
    }
  }
}
