import { describe, expect, it, vi } from "vitest";
import { ViewSwitch, groupToShow } from "./switch";

const nodes = [
  { id: "billing", kind: "group", parent: null },
  { id: "invoice", kind: "table", parent: "billing" },
  { id: "inner", kind: "group", parent: "billing" },
  { id: "audit", kind: "table", parent: null },
];

describe("groupToShow", () => {
  it("shows the Group holding the selection, so the selection is listed", () => {
    expect(groupToShow("invoice", nodes)).toBe("billing");
    expect(groupToShow("inner", nodes)).toBe("billing");
    expect(groupToShow("audit", nodes)).toBeNull();
  });
  it("shows the root without a selection or when the node is unknown", () => {
    expect(groupToShow(null, nodes)).toBeNull();
    expect(groupToShow("gone", nodes)).toBeNull();
  });
});

function make(saved: string | Error = "canvas") {
  const api = {
    viewMode: vi.fn(async () => {
      if (saved instanceof Error) throw saved;
      return saved as "canvas" | "drilldown";
    }),
    setViewMode: vi.fn(async (_m: "canvas" | "drilldown") => {}),
  };
  const ui = { showCanvas: vi.fn(), showDrill: vi.fn() };
  const sw = new ViewSwitch(api, ui);
  return { api, ui, sw };
}

describe("ViewSwitch", () => {
  it("starts in the mode remembered for the Project", async () => {
    const { ui, sw } = make("drilldown");
    await sw.load(null);
    expect(sw.mode).toBe("drilldown");
    expect(ui.showDrill).toHaveBeenCalledWith(null);
  });

  it("falls back to the canvas when the setting cannot be read", async () => {
    const { ui, sw } = make(new Error("no"));
    await sw.load(null);
    expect(sw.mode).toBe("canvas");
    expect(ui.showCanvas).toHaveBeenCalled();
  });

  it("toggling to the drill-down saves the choice and shows the selection's Group", async () => {
    const { api, ui, sw } = make();
    await sw.load(null);
    await sw.toggle("invoice", nodes);
    expect(api.setViewMode).toHaveBeenCalledWith("drilldown");
    expect(ui.showDrill).toHaveBeenLastCalledWith("billing");
    expect(sw.mode).toBe("drilldown");
  });

  it("toggling back shows the canvas and saves canvas", async () => {
    const { api, ui, sw } = make("drilldown");
    await sw.load(null);
    await sw.toggle("invoice", nodes);
    expect(api.setViewMode).toHaveBeenCalledWith("canvas");
    expect(ui.showCanvas).toHaveBeenCalled();
  });
});
