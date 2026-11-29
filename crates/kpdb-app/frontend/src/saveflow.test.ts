import { describe, expect, it, vi } from "vitest";
import { Autosave, saveWithConfirmation, type SaveApi } from "./saveflow";
import type { ChangeEvent } from "./generated/ChangeEvent";

const ok = {} as ChangeEvent;
const conflict = (files: string) => ({
  diagnostics: [{ severity: "error", code: "KP1502", message: `changed on disk since it was loaded: ${files}`, file: null, line: null, id_path: null }],
});

function api(save: () => Promise<ChangeEvent>): SaveApi & { overwrite: ReturnType<typeof vi.fn> } {
  const overwrite = vi.fn(async () => ok);
  return { save, saveOverwriting: overwrite, changedOnDisk: async () => ["kpdb.toml"], overwrite };
}

describe("saveWithConfirmation", () => {
  it("just saves when nothing changed on disk", async () => {
    const a = api(async () => ok);
    const confirm = vi.fn();
    expect(await saveWithConfirmation(a, confirm)).toBe("saved");
    expect(confirm).not.toHaveBeenCalled();
    expect(a.overwrite).not.toHaveBeenCalled();
  });

  it("names the changed files and overwrites only after confirmation", async () => {
    const a = api(async () => Promise.reject(conflict("kpdb.toml")));
    const confirm = vi.fn(async () => true);
    expect(await saveWithConfirmation(a, confirm)).toBe("overwritten");
    expect(confirm).toHaveBeenCalledWith(["kpdb.toml"]);
    expect(a.overwrite).toHaveBeenCalledOnce();
  });

  it("leaves the files alone when the user declines", async () => {
    const a = api(async () => Promise.reject(conflict("kpdb.toml")));
    expect(await saveWithConfirmation(a, async () => false)).toBe("declined");
    expect(a.overwrite).not.toHaveBeenCalled();
  });

  it("passes other failures on", async () => {
    const other = { diagnostics: [{ severity: "error", code: "KP0604", message: "cannot write" }] };
    const a = api(async () => Promise.reject(other));
    await expect(saveWithConfirmation(a, async () => true)).rejects.toBe(other);
  });
});

describe("Autosave", () => {
  const status = (dirty: boolean) => ({ dirty, can_undo: true, can_redo: false, errors: 0, warnings: 0 });

  it("saves once, after the changes have settled, only while enabled", async () => {
    vi.useFakeTimers();
    const save = vi.fn(async () => undefined);
    const auto = new Autosave(save, 500);
    auto.observe(status(true));
    expect(save).not.toHaveBeenCalled(); // off by default
    auto.enabled = true;
    auto.observe(status(true));
    await vi.advanceTimersByTimeAsync(300);
    auto.observe(status(true)); // another edit restarts the wait
    await vi.advanceTimersByTimeAsync(300);
    expect(save).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(300);
    expect(save).toHaveBeenCalledOnce();
    vi.useRealTimers();
  });

  it("does nothing when the Project is clean and cancels a pending save", async () => {
    vi.useFakeTimers();
    const save = vi.fn(async () => undefined);
    const auto = new Autosave(save, 500);
    auto.enabled = true;
    auto.observe(status(true));
    auto.observe(status(false)); // saved or undone back to clean
    await vi.advanceTimersByTimeAsync(1000);
    expect(save).not.toHaveBeenCalled();
    vi.useRealTimers();
  });

  it("stops after a failed save until the next edit, instead of retrying in a loop", async () => {
    vi.useFakeTimers();
    const save = vi.fn(async () => Promise.reject(conflict("kpdb.toml")));
    const onError = vi.fn();
    const auto = new Autosave(save, 100, onError);
    auto.enabled = true;
    auto.observe(status(true));
    await vi.advanceTimersByTimeAsync(1000);
    expect(save).toHaveBeenCalledOnce();
    expect(onError).toHaveBeenCalledOnce();
    vi.useRealTimers();
  });
});
