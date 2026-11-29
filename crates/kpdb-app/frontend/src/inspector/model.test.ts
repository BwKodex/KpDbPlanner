import { describe, expect, it, vi } from "vitest";
import { InspectorModel } from "./model";
import type { Inspector } from "../generated/Inspector";
import type { ChangeEvent } from "../generated/ChangeEvent";

const insp = (id: string, name = id): Inspector => ({ id, display_name: name } as Inspector);
const ev = (revision: number): ChangeEvent => ({ revision, changed_ids: [], reset: false, status: {} as never });

function setup(fetch: (id: string) => Promise<Inspector>) {
  const shown: (Inspector | null)[] = [];
  const gone = vi.fn();
  const model = new InspectorModel({ inspector: fetch }, (i) => shown.push(i), gone);
  return { model, shown, gone };
}

describe("InspectorModel", () => {
  it("fetches the inspected Object and shows it", async () => {
    const { model, shown } = setup(async (id) => insp(id));
    await model.inspect("order");
    expect(shown.map((i) => i?.id)).toEqual(["order"]);
  });

  it("refetches on every change event, so edits, undo and reload all show up", async () => {
    let name = "Order";
    const { model, shown } = setup(async (id) => insp(id, name));
    await model.inspect("order");
    name = "Renamed";
    await model.handleChange(ev(1));
    expect(shown.at(-1)?.display_name).toBe("Renamed");
  });

  it("shows nothing and says so when the Object no longer exists", async () => {
    let exists = true;
    const { model, shown, gone } = setup(async (id) => (exists ? insp(id) : Promise.reject({ diagnostics: [{ code: "KP1501" }] })));
    await model.inspect("order");
    exists = false;
    await model.handleChange(ev(1));
    expect(shown.at(-1)).toBeNull();
    expect(gone).toHaveBeenCalledWith("order");
  });

  it("ignores a slow reply for something no longer selected", async () => {
    const pending: Record<string, (i: Inspector) => void> = {};
    const { model, shown } = setup((id) => new Promise((r) => (pending[id] = r)));
    const first = model.inspect("a");
    const second = model.inspect("b");
    pending.b(insp("b"));
    await second;
    pending.a(insp("a"));
    await first;
    expect(shown.map((i) => i?.id)).toEqual(["b"]);
  });

  it("does nothing on a change event when nothing is inspected", async () => {
    const fetch = vi.fn(async (id: string) => insp(id));
    const { model } = setup(fetch);
    await model.handleChange(ev(1));
    expect(fetch).not.toHaveBeenCalled();
    await model.inspect(null);
    expect(fetch).not.toHaveBeenCalled();
  });
});
