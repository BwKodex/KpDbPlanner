// The auto-arrange dialog's state machine (#50). Pure logic: the DOM glue is
// `dialog.ts`. Nothing reaches the core until `confirm()`.
import type { ArrangeOutcome } from "../generated/ArrangeOutcome";
import type { ArrangeProgress } from "../generated/ArrangeProgress";
import type { ArrangeRequest } from "../generated/ArrangeRequest";

export interface ArrangeApi {
  arrange(request: ArrangeRequest): Promise<ArrangeOutcome>;
  cancel(): Promise<void>;
  onProgress(fn: (p: ArrangeProgress) => void): Promise<() => void>;
}

export type Phase = "idle" | "confirm" | "running" | "done";

export interface ScopeGroup {
  id: string;
  label: string;
}

export class ArrangeFlow {
  phase: Phase = "idle";
  /** The Group to arrange; `null` is the whole Project. */
  scope: ScopeGroup | null = null;
  keepExisting = false;
  progress: ArrangeProgress | null = null;
  outcome: ArrangeOutcome | null = null;
  /** Set when the core refused the run (e.g. another one is active). */
  error: string | null = null;
  private request: ArrangeRequest | null = null;

  constructor(
    private api: ArrangeApi,
    private changed: () => void,
  ) {}

  /** Start listening for progress events (call once). */
  async listen(): Promise<void> {
    await this.api.onProgress((p) => {
      if (this.phase !== "running") return;
      this.progress = p;
      this.changed();
    });
  }

  /** Show the confirmation for `group` (or the whole Project). */
  open(group: ScopeGroup | null): void {
    if (this.phase === "running") return;
    this.scope = group;
    this.outcome = null;
    this.error = null;
    this.progress = null;
    this.phase = "confirm";
    this.changed();
  }

  setScope(group: ScopeGroup | null): void {
    this.scope = group;
    this.changed();
  }

  setKeepExisting(v: boolean): void {
    this.keepExisting = v;
    this.changed();
  }

  /** The user confirmed: run it. Resolves when the run ended. */
  async confirm(): Promise<void> {
    this.request = { group: this.scope?.id ?? null, keep_existing: this.keepExisting };
    return this.run();
  }

  /** Run the last request again (after a stale result). */
  async rerun(): Promise<void> {
    if (!this.request) return;
    return this.run();
  }

  get canRerun(): boolean {
    return this.phase === "done" && this.outcome?.status === "stale";
  }

  private async run(): Promise<void> {
    this.phase = "running";
    this.progress = null;
    this.outcome = null;
    this.error = null;
    this.changed();
    try {
      this.outcome = await this.api.arrange(this.request!);
    } catch (e) {
      const d = (e as { diagnostics?: { code: string; message: string }[] }).diagnostics;
      this.error = d ? d.map((x) => `${x.code}: ${x.message}`).join("; ") : String(e);
    }
    this.phase = "done";
    this.changed();
  }

  /** Cancel the dialog before running, or stop a running arrangement. */
  cancel(): void {
    if (this.phase === "running") void this.api.cancel();
    else if (this.phase === "confirm" || this.phase === "done") this.close();
  }

  close(): void {
    this.phase = "idle";
    this.changed();
  }

  /**
   * After arranging a Group's subtree its box keeps its top-left corner but
   * may have grown over sibling Groups: offer to arrange the parent (which
   * makes room for its children), or the whole Project at top level.
   */
  followUp(): { group: string | null; text: string } | null {
    const o = this.outcome;
    if (this.phase !== "done" || !o || o.status !== "applied" || o.overlaps.length === 0) return null;
    return o.parent
      ? { group: o.parent, text: "Arrange the parent Group instead" }
      : { group: null, text: "Arrange the whole Project instead" };
  }
}
