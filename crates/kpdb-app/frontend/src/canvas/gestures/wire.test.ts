// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Scene } from "../../generated/Scene";
import { createGestureHooks, type WireDeps } from "./wire";

let deps: WireDeps;
let ran: Promise<unknown>[];
const api = {
  moveNodes: vi.fn(),
  dropIntoGroup: vi.fn(),
  addTableAt: vi.fn(),
  addGroupAt: vi.fn(),
  setCollapsedMany: vi.fn(),
  setHidden: vi.fn(),
  edit: vi.fn(async () => ({})),
  impact: vi.fn(async () => ({ id: "x", references: [], contained_objects: 0 })),
  impactMany: vi.fn(async () => ({ id: "x", references: [], contained_objects: 0 })),
  inspector: vi.fn(),
};

beforeEach(() => {
  document.body.replaceChildren();
  vi.clearAllMocks();
  ran = [];
  deps = {
    api: api as never,
    scene: () =>
      ({
        nodes: [
          { id: "g", kind: "group" },
          { id: "t", kind: "table" },
          { id: "v", kind: "view" },
        ],
      }) as Scene,
    takenIds: () => new Set(["group", "group_2"]),
    run: (p) => {
      ran.push(p);
      return p.then(() => undefined);
    },
    say: vi.fn(),
  };
});

describe("the gesture hooks", () => {
  it("moves Objects to a Group as one bulk edit", async () => {
    createGestureHooks(deps).bulk.moveTo(["t", "v"], "g");
    await Promise.all(ran);
    expect(api.edit).toHaveBeenCalledWith({ type: "bulk_move_objects", ids: ["t", "v"], to: "g" });
  });

  it("sets one property on all of them (empty removes it)", async () => {
    createGestureHooks(deps).bulk.setProperty(["t", "v"], "comment", null);
    await Promise.all(ran);
    expect(api.edit).toHaveBeenCalledWith({
      type: "bulk_edit_objects",
      ids: ["t", "v"],
      attrs: [{ key: "comment", value: null }],
    });
  });

  it("deleting asks the core for the impact first, with each node's kind", async () => {
    createGestureHooks(deps).bulk.remove(["t", "v"]);
    await new Promise((r) => setTimeout(r, 0)); // the dialog waits for the user
    expect(api.impactMany).toHaveBeenCalledWith(["t", "v"]);
    expect(api.edit).not.toHaveBeenCalled(); // waiting for the user to confirm
    expect(document.querySelector(".dialog")).not.toBeNull();
  });

  it("proposes an unused Group Id", () => {
    expect(createGestureHooks(deps).newGroupId()).toBe("group_3");
  });
});
