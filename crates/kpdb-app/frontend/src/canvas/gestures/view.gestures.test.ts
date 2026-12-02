// @vitest-environment jsdom
// The canvas gestures of #35 driven the way the browser drives them: pointer
// events on the SVG, hooks standing in for the core.
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Scene } from "../../generated/Scene";
import type { SceneNode } from "../../generated/SceneNode";
import { CanvasView } from "../view";
import type { GestureHooks } from "./hooks";

const node = (o: Partial<SceneNode>): SceneNode => ({
  id: "n",
  kind: "table",
  parent: null,
  label: "Node",
  x: 0,
  y: 0,
  w: 192,
  h: 80,
  anchor_x: 0,
  anchor_y: 0,
  rel_x: 0,
  rel_y: 0,
  collapsed: false,
  table_count: null,
  group_count: null,
  object_count: null,
  preview: [],
  fill: null, text_color: null,
  ...o,
});

const S = 0.6; // fields level
const scene = (): Scene => ({
  layout: "main",
  label_color: "#000000",
  hidden: [],
  links: [],
  nodes: [
    node({ id: "g", kind: "group", label: "Billing", w: 800, h: 600 }),
    node({ id: "g2", kind: "group", label: "Sales", x: 900, w: 500, h: 600, anchor_x: 900, rel_x: 900 }),
    node({ id: "t", parent: "g", label: "Invoice", x: 16, y: 48, anchor_x: 16, anchor_y: 48, rel_x: 16, rel_y: 48 }),
    node({ id: "u", parent: "g", label: "Line", x: 304, y: 48, anchor_x: 304, anchor_y: 48, rel_x: 304, rel_y: 48 }),
    node({ id: "t2", parent: "g2", label: "Customer", x: 920, y: 48, anchor_x: 920, anchor_y: 48, rel_x: 20, rel_y: 48 }),
  ],
});

const ev = (type: string, wx: number, wy: number, o: MouseEventInit = {}) =>
  new MouseEvent(type, { clientX: wx * S, clientY: wy * S, button: 0, bubbles: true, ...o });
const tick = () => new Promise((r) => setTimeout(r, 0));

let wrap: HTMLElement;
let hooks: GestureHooks & { api: Record<string, ReturnType<typeof vi.fn>>; bulk: Record<string, ReturnType<typeof vi.fn>> };
let canvasApi: Record<string, ReturnType<typeof vi.fn>>;
let current: Scene;
let view: CanvasView;
let selected: (string | null)[];

beforeEach(async () => {
  current = scene();
  wrap = document.createElement("div");
  Object.defineProperty(wrap, "clientWidth", { value: 1000 });
  Object.defineProperty(wrap, "clientHeight", { value: 800 });
  document.body.replaceChildren(wrap);
  const ok = vi.fn(async () => undefined);
  canvasApi = {
    moveNode: vi.fn(ok),
    endDrag: vi.fn(ok),
    setCollapsed: vi.fn(ok),
    setHidden: vi.fn(ok),
    tableFields: vi.fn(async (ids: string[]) =>
      ids.map((id) => ({
        id,
        fields: [{ id: id === "t2" ? "code" : "number", type_label: "string", nullable: false, identity: false, primary_key: true }],
      })),
    ),
  };
  hooks = {
    api: {
      moveNodes: vi.fn(ok),
      dropIntoGroup: vi.fn(ok),
      addTableAt: vi.fn(async () => ({ changed_ids: ["fresh"] })),
      addGroupAt: vi.fn(async () => ({ changed_ids: ["grp"] })),
      setCollapsedMany: vi.fn(ok),
      setHidden: vi.fn(ok),
    },
    bulk: { moveTo: vi.fn(), setProperty: vi.fn(), remove: vi.fn() },
    foreignKey: vi.fn(),
    say: vi.fn(),
  } as never;
  selected = [];
  view = new CanvasView(wrap, {
    scene: () => current,
    api: canvasApi as never,
    gestures: hooks,
    onSelect: (id) => selected.push(id),
    run: async (p) => {
      try {
        await p;
        return true;
      } catch {
        return false;
      }
    },
    schedule: (fn) => fn(),
  });
  view.setViewport({ scale: S, tx: 0, ty: 0 });
  view.redraw();
  await tick(); // Field rows load
});

const el = (sel: string) => wrap.querySelector(sel) as Element;
const svg = () => wrap.querySelector("svg") as SVGSVGElement;
const tableRect = (id: string) => el(`[data-id="${id}"] rect`);

describe("multi-select", () => {
  it("shift-click adds and removes Tables from the selection", () => {
    tableRect("t").dispatchEvent(ev("pointerdown", 50, 60));
    tableRect("t").dispatchEvent(ev("pointerup", 50, 60));
    tableRect("u").dispatchEvent(ev("pointerdown", 330, 60, { shiftKey: true }));
    tableRect("u").dispatchEvent(ev("pointerup", 330, 60, { shiftKey: true }));
    expect(view.selectedIds().sort()).toEqual(["t", "u"]);
    expect(wrap.querySelector(".selection-bar")!.textContent).toContain("2 selected");
    tableRect("u").dispatchEvent(ev("pointerdown", 330, 60, { shiftKey: true }));
    tableRect("u").dispatchEvent(ev("pointerup", 330, 60, { shiftKey: true }));
    expect(view.selectedIds()).toEqual(["t"]);
  });

  it("a rectangle dragged from empty space with shift selects what it touches", () => {
    svg().dispatchEvent(ev("pointerdown", 850, 700, { shiftKey: true }));
    svg().dispatchEvent(ev("pointermove", 10, 40, { shiftKey: true }));
    svg().dispatchEvent(ev("pointerup", 10, 40, { shiftKey: true }));
    expect(view.selectedIds().sort()).toEqual(["t", "u"]);
    expect(view.viewport.tx).toBe(0); // it did not pan
  });

  it("dragging one of several selected Tables moves them all in one command", async () => {
    for (const [id, x] of [["t", 50], ["u", 330]] as const) {
      tableRect(id).dispatchEvent(ev("pointerdown", x, 60, { shiftKey: true }));
      tableRect(id).dispatchEvent(ev("pointerup", x, 60, { shiftKey: true }));
    }
    tableRect("t").dispatchEvent(ev("pointerdown", 50, 60));
    tableRect("t").dispatchEvent(ev("pointermove", 90, 79));
    await tick();
    expect(hooks.api.moveNodes).not.toHaveBeenCalled(); // a preview until release
    tableRect("t").dispatchEvent(ev("pointerup", 90, 79));
    await tick();
    expect(hooks.api.moveNodes).toHaveBeenCalledTimes(1);
    expect(hooks.api.moveNodes).toHaveBeenLastCalledWith(
      [
        { id: "t", x: 56, y: 64 },
        { id: "u", x: 344, y: 64 },
      ],
      false,
    );
    expect(canvasApi.moveNode).not.toHaveBeenCalled();
    expect(canvasApi.endDrag).toHaveBeenCalledTimes(1);
  });

  it("moves a selected Group once, not its selected Tables again", async () => {
    el('[data-id="g"] .hdr').dispatchEvent(ev("pointerdown", 600, 10));
    el('[data-id="g"] .hdr').dispatchEvent(ev("pointerup", 600, 10));
    tableRect("t").dispatchEvent(ev("pointerdown", 50, 60, { shiftKey: true }));
    tableRect("t").dispatchEvent(ev("pointerup", 50, 60, { shiftKey: true }));
    el('[data-id="g"] .hdr').dispatchEvent(ev("pointerdown", 600, 10));
    el('[data-id="g"] .hdr').dispatchEvent(ev("pointermove", 640, 10));
    el('[data-id="g"] .hdr').dispatchEvent(ev("pointerup", 640, 10));
    await tick();
    // only one top-level node moves, so the single-node command is used
    expect(canvasApi.moveNode).toHaveBeenLastCalledWith("g", 40, 0, false);
    expect(hooks.api.moveNodes).not.toHaveBeenCalled();
  });

  it("Delete asks to delete the whole selection", () => {
    for (const [id, x] of [["t", 50], ["u", 330]] as const) {
      tableRect(id).dispatchEvent(ev("pointerdown", x, 60, { shiftKey: true }));
      tableRect(id).dispatchEvent(ev("pointerup", x, 60, { shiftKey: true }));
    }
    wrap.dispatchEvent(new KeyboardEvent("keydown", { key: "Delete", bubbles: true }));
    expect(hooks.bulk.remove).toHaveBeenCalledWith(["t", "u"]);
  });

  it("Escape clears the selection", () => {
    tableRect("t").dispatchEvent(ev("pointerdown", 50, 60));
    tableRect("t").dispatchEvent(ev("pointerup", 50, 60));
    wrap.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(view.selectedIds()).toEqual([]);
  });
});

describe("dropping Tables into and out of Groups", () => {
  it("dropping a dragged Table over another Group moves it there", async () => {
    tableRect("t").dispatchEvent(ev("pointerdown", 50, 60));
    tableRect("t").dispatchEvent(ev("pointermove", 1000, 300)); // inside g2
    tableRect("t").dispatchEvent(ev("pointerup", 1000, 300));
    await tick();
    expect(hooks.api.dropIntoGroup).toHaveBeenCalledTimes(1);
    const [moves, to] = (hooks.api.dropIntoGroup as unknown as { mock: { calls: [{ id: string }[], string | null][] } }).mock.calls[0];
    expect(to).toBe("g2");
    expect(moves).toHaveLength(1);
    expect(moves[0].id).toBe("t");
    expect(canvasApi.endDrag).toHaveBeenCalledTimes(1);
  });

  it("dropping out of every Group moves to the project root", async () => {
    tableRect("t").dispatchEvent(ev("pointerdown", 50, 60));
    tableRect("t").dispatchEvent(ev("pointermove", 1450, 300));
    tableRect("t").dispatchEvent(ev("pointerup", 1450, 300));
    await tick();
    expect(hooks.api.dropIntoGroup).toHaveBeenCalledWith(expect.anything(), null);
  });

  it("dropping inside its own Group is only a move", async () => {
    tableRect("t").dispatchEvent(ev("pointerdown", 50, 60));
    tableRect("t").dispatchEvent(ev("pointermove", 90, 79));
    tableRect("t").dispatchEvent(ev("pointerup", 90, 79));
    await tick();
    expect(hooks.api.dropIntoGroup).not.toHaveBeenCalled();
  });

  it("a Group is never reparented by being dropped on another", async () => {
    el('[data-id="g"] .hdr').dispatchEvent(ev("pointerdown", 600, 10));
    el('[data-id="g"] .hdr').dispatchEvent(ev("pointermove", 1000, 300));
    el('[data-id="g"] .hdr').dispatchEvent(ev("pointerup", 1000, 300));
    await tick();
    expect(hooks.api.dropIntoGroup).not.toHaveBeenCalled();
  });
});

describe("a drag is a preview until the pointer is released", () => {
  it("sends nothing while dragging, however far, and shows the Table at the pointer", async () => {
    tableRect("t").dispatchEvent(ev("pointerdown", 50, 60));
    tableRect("t").dispatchEvent(ev("pointermove", 500, 200));
    tableRect("t").dispatchEvent(ev("pointermove", 1000, 300));
    await tick();
    expect(canvasApi.moveNode).not.toHaveBeenCalled();
    expect(hooks.api.moveNodes).not.toHaveBeenCalled();
    expect(hooks.api.dropIntoGroup).not.toHaveBeenCalled();
    expect(el('[data-id="t"]').getAttribute("transform")).toMatch(/^translate\(/);
  });

  it("highlights the Group it would drop into while dragging", () => {
    tableRect("t").dispatchEvent(ev("pointerdown", 50, 60));
    tableRect("t").dispatchEvent(ev("pointermove", 1000, 300));
    expect(el('[data-id="g2"]').classList.contains("drop-target") || !!wrap.querySelector(".drop-target")).toBe(true);
    tableRect("t").dispatchEvent(ev("pointermove", 90, 79)); // back inside its own Group: no target
    expect(wrap.querySelector(".drop-target")).toBeNull();
  });

  it("drops into the Group the pointer was over, even if the Groups change shape meanwhile", async () => {
    // Billing's frame is derived from what it holds, so the core stretches it
    // around a Table dragged out of it. The drop must use the frames the user
    // aimed at, not the stretched ones: this is the "drop does nothing" bug.
    tableRect("t").dispatchEvent(ev("pointerdown", 50, 60));
    tableRect("t").dispatchEvent(ev("pointermove", 1000, 300));
    current = { ...current, nodes: current.nodes.map((n) => (n.id === "g" ? { ...n, w: 1450 } : n)) };
    tableRect("t").dispatchEvent(ev("pointerup", 1000, 300));
    await tick();
    expect(hooks.api.dropIntoGroup).toHaveBeenCalledTimes(1);
    expect((hooks.api.dropIntoGroup as unknown as { mock: { calls: [unknown, string][] } }).mock.calls[0][1]).toBe("g2");
  });

  it("lands exactly where the preview showed it: the final position is the snapped pointer position", async () => {
    tableRect("t").dispatchEvent(ev("pointerdown", 50, 60));
    tableRect("t").dispatchEvent(ev("pointermove", 1000, 300));
    const shown = el('[data-id="t"]').getAttribute("transform");
    tableRect("t").dispatchEvent(ev("pointerup", 1000, 300));
    await tick();
    const [moves] = (hooks.api.dropIntoGroup as unknown as { mock: { calls: [{ x: number; y: number }[]][] } }).mock.calls[0];
    // preview = translate(dx dy) from the Table's old relative position
    expect(shown).toBe(`translate(${moves[0].x - 16} ${moves[0].y - 48})`);
  });

  it("nudging a Table a little past its Group's edge keeps it in the Group", async () => {
    tableRect("t").dispatchEvent(ev("pointerdown", 50, 60));
    tableRect("t").dispatchEvent(ev("pointermove", 830, 300)); // 30 units outside Billing, over no Group
    tableRect("t").dispatchEvent(ev("pointerup", 830, 300));
    await tick();
    expect(hooks.api.dropIntoGroup).not.toHaveBeenCalled();
    expect((hooks.api.moveNodes as unknown as ReturnType<typeof vi.fn>).mock.calls.length + canvasApi.moveNode.mock.calls.length).toBe(1);
  });

  it("a refused drop snaps the Table back", async () => {
    (hooks.api.dropIntoGroup as unknown as ReturnType<typeof vi.fn>).mockRejectedValueOnce(new Error("refused"));
    tableRect("t").dispatchEvent(ev("pointerdown", 50, 60));
    tableRect("t").dispatchEvent(ev("pointermove", 1000, 300));
    tableRect("t").dispatchEvent(ev("pointerup", 1000, 300));
    await tick();
    expect(el('[data-id="t"]').getAttribute("transform")).toBeNull();
  });

  it("the links of a dragged Table follow it", () => {
    current = { ...current, links: [{ from: "t", to: "t2", kind: "fk", name: "fk_t", cardinality: "many" }] };
    view.redraw();
    const d = () => wrap.querySelector<SVGPathElement>('g.link[data-from="t"] path.route')!.getAttribute("d")!;
    const start = (p: string) => p.slice(0, p.indexOf("L"));
    const end = (p: string) => p.slice(p.lastIndexOf("L"));
    const before = d();
    tableRect("t").dispatchEvent(ev("pointerdown", 50, 60));
    tableRect("t").dispatchEvent(ev("pointermove", 90, 79)); // snapped to +40, +16
    expect(start(d())).not.toBe(start(before)); // the end on the dragged Table moved
    expect(end(d())).toBe(end(before)); // the other end did not
    expect(d()).toMatch(/^M[\d. -]+(L[\d. -]+|Q[\d. -]+)+$/);
  });

  it("Escape during the drag cancels it", async () => {
    tableRect("t").dispatchEvent(ev("pointerdown", 50, 60));
    tableRect("t").dispatchEvent(ev("pointermove", 1000, 300));
    wrap.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    tableRect("t").dispatchEvent(ev("pointerup", 1000, 300));
    await tick();
    expect(hooks.api.dropIntoGroup).not.toHaveBeenCalled();
    expect(canvasApi.moveNode).not.toHaveBeenCalled();
    expect(el('[data-id="t"]').getAttribute("transform")).toBeNull();
  });
});

describe("dragging a Field to another Table", () => {
  it("opens the foreign key dialog for the Field and the Field row it was released on", async () => {
    const field = el('[data-id="t"] [data-field="number"]');
    field.dispatchEvent(ev("pointerdown", 30, 90));
    field.dispatchEvent(ev("pointermove", 960, 90));
    expect(wrap.querySelector("line.fk-drag, .fk-drag")).not.toBeNull();
    field.dispatchEvent(ev("pointerup", 960, 90)); // t2's first Field row
    await tick();
    expect(hooks.foreignKey).toHaveBeenCalledWith({ table: "t", field: "number" }, { table: "t2", field: "code" });
    expect(canvasApi.moveNode).not.toHaveBeenCalled(); // the Table did not move
    expect(wrap.querySelector(".fk-drag")).toBeNull();
  });

  it("released on a Table's header means the target's key", async () => {
    const field = el('[data-id="t"] [data-field="number"]');
    field.dispatchEvent(ev("pointerdown", 30, 90));
    field.dispatchEvent(ev("pointermove", 960, 60));
    field.dispatchEvent(ev("pointerup", 960, 60));
    await tick();
    expect(hooks.foreignKey).toHaveBeenCalledWith({ table: "t", field: "number" }, { table: "t2", field: null });
  });

  it("released on empty space or on its own Table asks for another Table and changes nothing", async () => {
    const field = el('[data-id="t"] [data-field="number"]');
    field.dispatchEvent(ev("pointerdown", 30, 90));
    field.dispatchEvent(ev("pointermove", 1450, 700));
    field.dispatchEvent(ev("pointerup", 1450, 700));
    await tick();
    expect(hooks.foreignKey).not.toHaveBeenCalled();
    expect(hooks.say).toHaveBeenCalledWith(expect.stringContaining("another Table"), true);
  });
});

describe("creating on the canvas", () => {
  it("double-clicking empty space creates a Table there, in the Group under the pointer, and selects it", async () => {
    // inside g (anchor 0,0) on empty ground
    el("svg").dispatchEvent(ev("dblclick", 600, 400));
    await tick();
    expect(hooks.api.addTableAt).toHaveBeenCalledWith("g", 600, 400);
    expect(selected).toEqual(["fresh"]);
  });

  it("positions are relative to the Group they land in", async () => {
    el("svg").dispatchEvent(ev("dblclick", 1000, 400)); // inside g2, anchored at x = 900
    await tick();
    expect(hooks.api.addTableAt).toHaveBeenCalledWith("g2", 100, 400);
  });

  it("the New Group button arms a placement, the next click on the canvas creates it", async () => {
    (wrap.querySelector("[data-action=new-group]") as HTMLButtonElement).click();
    svg().dispatchEvent(ev("pointerdown", 1450, 300));
    svg().dispatchEvent(ev("pointerup", 1450, 300));
    await tick();
    expect(hooks.api.addGroupAt).toHaveBeenCalledWith(null, null, 1450, 300);
    expect(selected).toEqual(["grp"]);
    // one placement per click
    svg().dispatchEvent(ev("pointerdown", 1450, 300));
    svg().dispatchEvent(ev("pointerup", 1450, 300));
    await tick();
    expect(hooks.api.addGroupAt).toHaveBeenCalledTimes(1);
  });

  it("Escape cancels an armed placement", async () => {
    (wrap.querySelector("[data-action=new-table]") as HTMLButtonElement).click();
    wrap.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    svg().dispatchEvent(ev("pointerdown", 1450, 300));
    svg().dispatchEvent(ev("pointerup", 1450, 300));
    await tick();
    expect(hooks.api.addTableAt).not.toHaveBeenCalled();
  });
});
