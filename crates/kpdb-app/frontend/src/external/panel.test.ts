// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChangeEvent } from "../generated/ChangeEvent";
import type { DiagnosticDto } from "../generated/DiagnosticDto";
import type { DiskChange } from "../generated/DiskChange";
import type { Status } from "../generated/Status";
import { ExternalPanel, type ExternalApi } from "./panel";

const status: Status = { dirty: false, can_undo: false, can_redo: false, errors: 0, warnings: 0 };
const event: ChangeEvent = { revision: 1, changed_ids: [], reset: true, status };
const change = (o: Partial<DiskChange> = {}): DiskChange => ({
  files: ["kpdb.toml"],
  reloaded: false,
  event: null,
  changed_ids: [],
  removed_ids: [],
  conflicts: [],
  unsaved: [],
  load_errors: [],
  ...o,
});
const diag = (o: Partial<DiagnosticDto>): DiagnosticDto => ({
  severity: "error",
  code: "KP0004",
  message: "bad",
  file: null,
  line: null,
  id_path: null,
  ...o,
});

function setup(over: Partial<ExternalApi> = {}) {
  document.body.innerHTML = '<section id="root"></section>';
  const api: ExternalApi = {
    resolveConflicts: vi.fn(async () => change({ files: [], reloaded: true, event })),
    checkDisk: vi.fn(async () => change({ files: [] })),
    pendingRecovery: vi.fn(async () => null),
    restoreRecovery: vi.fn(async () => ({ restored: ["kpdb.toml"], skipped: [], event })),
    discardRecovery: vi.fn(async () => undefined),
    ...over,
  };
  const highlight = vi.fn();
  const navigate = vi.fn();
  const report = vi.fn();
  const confirm = vi.fn(async () => true);
  const onRemoved = vi.fn();
  const root = document.getElementById("root")!;
  const panel = new ExternalPanel({ api, root, navigate, highlight, report, confirm, onRemoved, highlightMs: 1000 });
  return { api, root, panel, highlight, navigate, report, confirm, onRemoved };
}

const click = (el: Element | null | undefined) => (el as HTMLElement).click();
const flush = () => new Promise((r) => setTimeout(r, 0));

describe("changed externally", () => {
  beforeEach(() => vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] }));
  afterEach(() => vi.useRealTimers());

  it("lists the changed Objects, highlights them for a moment and navigates on click", () => {
    const { root, panel, highlight, navigate } = setup();
    panel.handleDiskChange(change({ reloaded: true, event, changed_ids: ["customer", "invoice"], removed_ids: ["old"] }));

    const items = [...root.querySelectorAll(".ext-changed li")].map((li) => li.textContent);
    expect(items).toEqual(["customer", "invoice", "old (removed)"]);
    expect(highlight).toHaveBeenLastCalledWith(new Set(["customer", "invoice"]));

    click(root.querySelector('.ext-changed [data-id="invoice"]'));
    expect(navigate).toHaveBeenCalledWith("invoice");
    expect(root.querySelector('.ext-changed [data-id="old"]')).toBeNull(); // removed: nothing to go to

    vi.advanceTimersByTime(1000);
    expect(highlight).toHaveBeenLastCalledWith(new Set());
    expect(root.querySelectorAll(".ext-changed li").length).toBe(3); // the list stays until dismissed
  });

  it("can be dismissed", () => {
    const { root, panel } = setup();
    panel.handleDiskChange(change({ reloaded: true, event, changed_ids: ["customer"] }));
    click(root.querySelector(".ext-changed [data-action='dismiss']"));
    expect(root.querySelector(".ext-changed")).toBeNull();
  });

  it("tells the app which Objects vanished so it can drop a selection on one", () => {
    const { panel, onRemoved } = setup();
    panel.handleDiskChange(change({ reloaded: true, event, removed_ids: ["old"] }));
    expect(onRemoved).toHaveBeenCalledWith(["old"]);
  });

  it("shows ids as text, never as markup", () => {
    const { root, panel } = setup();
    panel.handleDiskChange(change({ reloaded: true, event, changed_ids: ["<img src=x onerror=alert(1)>"] }));
    expect(root.querySelector("img")).toBeNull();
    expect(root.textContent).toContain("<img src=x");
  });
});

describe("files that changed while there are unsaved edits", () => {
  it("asks per file and keeps mine without loading anything", async () => {
    const { api, root, panel } = setup();
    panel.handleDiskChange(change({ files: ["a.toml", "b.toml"], conflicts: ["a.toml", "b.toml"], unsaved: ["a.toml"] }));

    const rows = [...root.querySelectorAll(".ext-conflicts li")];
    expect(rows.map((r) => r.getAttribute("data-file"))).toEqual(["a.toml", "b.toml"]);
    expect(rows[0].textContent).toContain("unsaved edits");
    expect(rows[1].textContent).not.toContain("unsaved edits");

    click(rows[0].querySelector("[data-choice='mine']"));
    await flush();
    expect(api.resolveConflicts).toHaveBeenCalledWith([{ file: "a.toml", choice: "mine" }]);
  });

  it("shows what is still waiting after one file was settled", async () => {
    const { root, panel } = setup({
      resolveConflicts: vi.fn(async () => change({ files: ["a.toml"], conflicts: ["b.toml"], reloaded: false, event })),
    });
    panel.handleDiskChange(change({ files: ["a.toml", "b.toml"], conflicts: ["a.toml", "b.toml"] }));
    click(root.querySelector("[data-file='a.toml'] [data-choice='mine']"));
    await flush();
    expect([...root.querySelectorAll(".ext-conflicts li")].map((r) => r.getAttribute("data-file"))).toEqual(["b.toml"]);
  });

  it("asks before dropping our own edits and does nothing when declined", async () => {
    const { api, root, panel, confirm } = setup();
    confirm.mockResolvedValueOnce(false);
    panel.handleDiskChange(change({ conflicts: ["a.toml"], unsaved: ["a.toml"] }));
    click(root.querySelector("[data-choice='theirs']"));
    await flush();
    expect(confirm).toHaveBeenCalledOnce();
    expect(api.resolveConflicts).not.toHaveBeenCalled();
  });

  it("takes theirs without a question for a file we did not touch, and reports the changed Objects", async () => {
    const { api, root, panel, confirm } = setup({
      resolveConflicts: vi.fn(async () => change({ files: ["a.toml"], reloaded: true, event, changed_ids: ["customer"] })),
    });
    panel.handleDiskChange(change({ conflicts: ["a.toml"], unsaved: [] }));
    click(root.querySelector("[data-choice='theirs']"));
    await flush();
    expect(confirm).not.toHaveBeenCalled();
    expect(api.resolveConflicts).toHaveBeenCalledWith([{ file: "a.toml", choice: "theirs" }]);
    expect(root.querySelector(".ext-conflicts")).toBeNull();
    expect([...root.querySelectorAll(".ext-changed li")].map((l) => l.textContent)).toEqual(["customer"]);
  });
});

describe("degraded mode", () => {
  it("lists why a changed file could not be loaded", () => {
    const { root, panel } = setup();
    panel.handleDiskChange(
      change({
        load_errors: [
          diag({ code: "KP1570", message: "changed on disk but cannot be loaded" }),
          diag({ code: "KP0004", message: "expected `]`", file: "kpdb.toml", line: 3 }),
        ],
      }),
    );
    const text = root.querySelector(".ext-load-errors")!.textContent!;
    expect(text).toContain("KP1570");
    expect(text).toContain("kpdb.toml:3");
  });

  it("checks the disk on focus once the watcher is unreliable, and not before", async () => {
    const { api, root, panel } = setup();
    await panel.handleFocus();
    expect(api.checkDisk).not.toHaveBeenCalled();

    panel.handleDegraded("queue overflow");
    expect(root.querySelector(".ext-degraded")!.textContent).toContain("queue overflow");
    await panel.handleFocus();
    expect(api.checkDisk).toHaveBeenCalledOnce();
  });

  it("flags a Project with errors and lists them when it cannot be opened at all", () => {
    const { root, panel } = setup();
    panel.setStatus({ ...status, errors: 2 });
    expect(root.querySelector(".ext-errors")!.textContent).toContain("2 errors");
    panel.setStatus(status);
    expect(root.querySelector(".ext-errors")).toBeNull();

    panel.showOpenFailure({ diagnostics: [diag({ message: "expected `]`", file: "kpdb.toml", line: 1 })] });
    const text = root.querySelector(".ext-open-failure")!.textContent!;
    expect(text).toContain("kpdb.toml:1");
    expect(text).toContain("expected `]`");
  });
});

describe("recovery after a crash", () => {
  it("offers restore or discard and applies the choice", async () => {
    const offer = { saved_at: 1_700_000_000, files: ["kpdb.toml"] };
    const { api, root, panel, report } = setup({ pendingRecovery: vi.fn(async () => offer) });
    await panel.offerRecovery();
    expect(root.querySelector(".ext-recovery")!.textContent).toContain("kpdb.toml");

    click(root.querySelector(".ext-recovery [data-action='restore']"));
    await flush();
    expect(api.restoreRecovery).toHaveBeenCalledOnce();
    expect(root.querySelector(".ext-recovery")).toBeNull();
    expect(report).toHaveBeenCalled();

    await panel.offerRecovery();
    click(root.querySelector(".ext-recovery [data-action='discard']"));
    await flush();
    expect(api.discardRecovery).toHaveBeenCalledOnce();
    expect(root.querySelector(".ext-recovery")).toBeNull();
  });

  it("says which files were left alone because they changed on disk meanwhile", async () => {
    const { root, panel, report } = setup({
      pendingRecovery: vi.fn(async () => ({ saved_at: 1, files: ["a.toml", "b.toml"] })),
      restoreRecovery: vi.fn(async () => ({ restored: ["a.toml"], skipped: ["b.toml"], event })),
    });
    await panel.offerRecovery();
    click(root.querySelector(".ext-recovery [data-action='restore']"));
    await flush();
    expect(report.mock.calls.at(-1)![0]).toContain("b.toml");
  });

  it("shows nothing when there is no snapshot", async () => {
    const { root, panel } = setup();
    await panel.offerRecovery();
    expect(root.querySelector(".ext-recovery")).toBeNull();
  });
});
