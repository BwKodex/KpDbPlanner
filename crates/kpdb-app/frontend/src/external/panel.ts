// External changes, degraded mode and recovery (#32), as one panel above the
// canvas. It only shows what the core reported and sends the user's choices
// back (ADR 0005): the "changed externally" list with a short highlight, the
// per-file keep mine / take theirs questions, load errors, the degraded
// watcher and Project banners, and the crash-recovery offer. Everything is
// built from text nodes, so names from a hostile file cannot inject markup.
import type { CommandError } from "../generated/CommandError";
import type { DiskChange } from "../generated/DiskChange";
import type { FileResolution } from "../generated/FileResolution";
import type { RecoveryOffer } from "../generated/RecoveryOffer";
import type { RecoveryResult } from "../generated/RecoveryResult";
import type { Status } from "../generated/Status";
import type { DiagnosticDto } from "../generated/DiagnosticDto";
import { confirmDialog } from "../inspector/dialog";
import { button, h } from "../inspector/dom";
import { describeError } from "../inspector/panel";

export interface ExternalApi {
  resolveConflicts(resolutions: FileResolution[]): Promise<DiskChange>;
  checkDisk(): Promise<DiskChange>;
  pendingRecovery(): Promise<RecoveryOffer | null>;
  restoreRecovery(): Promise<RecoveryResult>;
  discardRecovery(): Promise<void>;
}

export interface ExternalDeps {
  api: ExternalApi;
  root: HTMLElement;
  /** Go to an Object (inspect it and bring it into view). */
  navigate: (id: string) => void;
  /** Highlight these Objects on the canvas (empty clears). */
  highlight: (ids: Set<string>) => void;
  report: (message: string, isError?: boolean) => void;
  /** Ask before dropping the user's own edits; defaults to a modal dialog. */
  confirm?: (title: string, text: string, confirmLabel: string) => Promise<boolean>;
  /** Objects that no longer exist after a reload (drop a selection on them). */
  onRemoved?: (ids: string[]) => void;
  /** How long changed Objects stay highlighted (default 4 s). */
  highlightMs?: number;
}

const defaultConfirm = (title: string, text: string, confirmLabel: string) =>
  confirmDialog({ title, body: h("p", {}, text), confirmLabel });

function problemLine(d: DiagnosticDto): HTMLElement {
  const where = d.file ? (d.line ? `${d.file}:${d.line}` : d.file) : "";
  return h(
    "li",
    { class: `problem ${d.severity}` },
    h("span", { class: "code" }, d.code),
    h("span", { class: "msg" }, d.message),
    where ? h("span", { class: "where" }, where) : null,
  );
}

export class ExternalPanel {
  private changed: { changed: string[]; removed: string[] } | null = null;
  private conflicts: { files: string[]; unsaved: string[] } = { files: [], unsaved: [] };
  private loadErrors: DiagnosticDto[] = [];
  private degradedReason: string | null = null;
  private errorCount = 0;
  private openFailure: DiagnosticDto[] | null = null;
  private offer: RecoveryOffer | null = null;
  private highlightTimer: ReturnType<typeof setTimeout> | undefined;

  constructor(private deps: ExternalDeps) {}

  // ---- events from the core ------------------------------------------------

  /** A `files-changed` event, or the result of resolving conflicts. */
  handleDiskChange(c: DiskChange): void {
    if (c.files.length === 0) return;
    this.loadErrors = c.load_errors;
    this.conflicts = { files: c.conflicts, unsaved: c.unsaved };
    if (c.changed_ids.length > 0 || c.removed_ids.length > 0) {
      this.changed = { changed: c.changed_ids, removed: c.removed_ids };
      this.flash(new Set(c.changed_ids));
      if (c.removed_ids.length > 0) this.deps.onRemoved?.(c.removed_ids);
    }
    this.render();
  }

  /** The watcher cannot be trusted any more: check the disk on focus instead. */
  handleDegraded(reason: string): void {
    this.degradedReason = reason;
    this.render();
  }

  /** The window got focus: with a degraded watcher, look at the disk. */
  async handleFocus(): Promise<void> {
    if (this.degradedReason === null) return;
    try {
      this.handleDiskChange(await this.deps.api.checkDisk());
    } catch (e) {
      this.deps.report(describeError(e), true);
    }
  }

  /** The core's status after a change: a Project with errors is degraded. */
  setStatus(status: Status | null): void {
    if (!status) return;
    const changed = status.errors !== this.errorCount || this.openFailure !== null;
    this.errorCount = status.errors;
    this.openFailure = null;
    if (changed) this.render();
  }

  /** The Project could not be opened at all: list why instead of a canvas. */
  showOpenFailure(e: CommandError): void {
    this.openFailure = e.diagnostics;
    this.errorCount = 0;
    this.changed = null;
    this.conflicts = { files: [], unsaved: [] };
    this.loadErrors = [];
    this.render();
  }

  /** A new Project was opened: forget what belonged to the previous one. */
  reset(): void {
    this.changed = null;
    this.conflicts = { files: [], unsaved: [] };
    this.loadErrors = [];
    this.openFailure = null;
    this.errorCount = 0;
    this.offer = null;
    this.flash(new Set());
    this.render();
  }

  /** Ask the core for a crash-recovery snapshot of the open Project. */
  async offerRecovery(): Promise<void> {
    try {
      this.offer = await this.deps.api.pendingRecovery();
    } catch (e) {
      this.deps.report(describeError(e), true);
    }
    this.render();
  }

  // ---- actions -------------------------------------------------------------

  private flash(ids: Set<string>): void {
    clearTimeout(this.highlightTimer);
    this.deps.highlight(ids);
    if (ids.size > 0) {
      this.highlightTimer = setTimeout(() => this.deps.highlight(new Set()), this.deps.highlightMs ?? 4000);
    }
  }

  private async resolve(file: string, choice: "mine" | "theirs"): Promise<void> {
    if (choice === "theirs" && this.conflicts.unsaved.includes(file)) {
      const ok = await (this.deps.confirm ?? defaultConfirm)(
        "Take the version on disk?",
        `${file} changed on disk and you have unsaved edits to it. Taking theirs discards your edits to this file.`,
        "Take theirs",
      );
      if (!ok) return;
    }
    try {
      this.handleDiskChange(await this.deps.api.resolveConflicts([{ file, choice }]));
    } catch (e) {
      this.deps.report(describeError(e), true);
    }
  }

  private async restore(): Promise<void> {
    try {
      const r = await this.deps.api.restoreRecovery();
      this.offer = null;
      this.deps.report(
        r.skipped.length > 0
          ? `Restored ${r.restored.length} file(s). Not restored because they changed on disk since: ${r.skipped.join(", ")}.`
          : `Restored unsaved edits to ${r.restored.length} file(s).`,
      );
    } catch (e) {
      this.deps.report(describeError(e), true);
    }
    this.render();
  }

  private async discard(): Promise<void> {
    try {
      await this.deps.api.discardRecovery();
      this.offer = null;
    } catch (e) {
      this.deps.report(describeError(e), true);
    }
    this.render();
  }

  // ---- drawing -------------------------------------------------------------

  private render(): void {
    const sections: (HTMLElement | null)[] = [
      this.openFailure ? this.drawOpenFailure(this.openFailure) : null,
      this.errorCount > 0 ? this.drawErrors() : null,
      this.degradedReason !== null ? this.drawDegraded(this.degradedReason) : null,
      this.offer ? this.drawRecovery(this.offer) : null,
      this.loadErrors.length > 0 ? this.drawLoadErrors() : null,
      this.conflicts.files.length > 0 ? this.drawConflicts() : null,
      this.changed ? this.drawChanged(this.changed) : null,
    ];
    const shown = sections.filter((s): s is HTMLElement => s !== null);
    this.deps.root.replaceChildren(...shown);
    this.deps.root.hidden = shown.length === 0;
  }

  private drawOpenFailure(diags: DiagnosticDto[]): HTMLElement {
    return h(
      "div",
      { class: "ext-open-failure" },
      h("strong", {}, "This Project cannot be opened. Fix these problems in the files (the app reloads when they are saved):"),
      h("ul", { class: "problem-list" }, ...diags.map(problemLine)),
    );
  }

  private drawErrors(): HTMLElement {
    const n = this.errorCount;
    return h(
      "div",
      { class: "ext-errors" },
      `Degraded mode: the Project has ${n} error${n === 1 ? "" : "s"}. It shows what could be read; see Problems for file and line.`,
    );
  }

  private drawDegraded(reason: string): HTMLElement {
    return h(
      "div",
      { class: "ext-degraded" },
      `File watching is unreliable (${reason}). The app checks for external changes whenever this window gets focus.`,
    );
  }

  private drawLoadErrors(): HTMLElement {
    return h(
      "div",
      { class: "ext-load-errors" },
      h("strong", {}, "A file changed on disk but cannot be loaded. The last good version is still shown."),
      h("ul", { class: "problem-list" }, ...this.loadErrors.map(problemLine)),
    );
  }

  private drawConflicts(): HTMLElement {
    const rows = this.conflicts.files.map((file) => {
      const mine = this.conflicts.unsaved.includes(file);
      return h(
        "li",
        { "data-file": file },
        h("span", { class: "file" }, file),
        h(
          "span",
          { class: "note" },
          mine ? "changed on disk; you have unsaved edits to it" : "changed on disk (you have no edits to it)",
        ),
        this.choiceButton("Keep mine", file, "mine"),
        this.choiceButton("Take theirs", file, "theirs"),
      );
    });
    return h(
      "div",
      { class: "ext-conflicts" },
      h(
        "strong",
        {},
        "Files changed on disk while you have unsaved edits. Nothing was loaded or overwritten. Choose per file: keep mine (your next save replaces the file) or take theirs.",
      ),
      h("ul", {}, ...rows),
    );
  }

  private choiceButton(label: string, file: string, choice: "mine" | "theirs"): HTMLButtonElement {
    const b = button(label, choice === "mine" ? "keep" : "take", () => void this.resolve(file, choice));
    b.setAttribute("data-choice", choice);
    return b;
  }

  private drawChanged(c: { changed: string[]; removed: string[] }): HTMLElement {
    const items = [
      ...c.changed.map((id) => {
        const b = h("button", { type: "button", class: "link", "data-id": id }, id);
        b.addEventListener("click", () => this.deps.navigate(id));
        return h("li", {}, b);
      }),
      ...c.removed.map((id) => h("li", { class: "removed" }, `${id} (removed)`)),
    ];
    const dismiss = button("Dismiss", "dismiss", () => {
      this.changed = null;
      this.flash(new Set());
      this.render();
    });
    return h("div", { class: "ext-changed" }, h("strong", {}, "Changed externally"), dismiss, h("ul", {}, ...items));
  }

  private drawRecovery(o: RecoveryOffer): HTMLElement {
    const when = new Date(o.saved_at * 1000).toLocaleString();
    return h(
      "div",
      { class: "ext-recovery" },
      h(
        "span",
        {},
        `The app did not close properly last time. Unsaved edits from ${when} were kept for ${o.files.join(", ")}.`,
      ),
      button("Restore", "restore", () => void this.restore()),
      button("Discard", "discard", () => void this.discard()),
    );
  }
}
