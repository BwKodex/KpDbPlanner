// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Scene } from "../generated/Scene";
import type { SceneNode } from "../generated/SceneNode";
import { CanvasView, type CanvasApi } from "./view";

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

const baseScene = (): Scene => ({
  layout: "main",
  label_color: "#000000",
  hidden: [],
  links: [],
  nodes: [
    node({ id: "g", kind: "group", label: "Billing", w: 800, h: 600, table_count: 1, group_count: 0, object_count: 1 }),
    node({ id: "t", parent: "g", label: "Invoice", x: 16, y: 48, anchor_x: 16, anchor_y: 48, rel_x: 16, rel_y: 48 }),
  ],
});

const ev = (type: string, x: number, y: number) =>
  new MouseEvent(type, { clientX: x, clientY: y, button: 0, bubbles: true });
const tick = () => new Promise((r) => setTimeout(r, 0));

let wrap: HTMLElement;
let api: CanvasApi & Record<string, ReturnType<typeof vi.fn>>;
let scene: Scene;
let selected: (string | null)[];
let view: CanvasView;

function make() {
  wrap = document.createElement("div");
  Object.defineProperty(wrap, "clientWidth", { value: 1000 });
  Object.defineProperty(wrap, "clientHeight", { value: 800 });
  document.body.replaceChildren(wrap);
  api = {
    moveNode: vi.fn(async () => undefined),
    endDrag: vi.fn(async () => undefined),
    setCollapsed: vi.fn(async () => undefined),
    setHidden: vi.fn(async () => undefined),
    tableFields: vi.fn(async () => [
      {
        id: "t",
        fields: [{ id: "number", type_label: "string(20)", nullable: false, identity: false, primary_key: true }],
      },
    ]),
  } as never;
  selected = [];
  view = new CanvasView(wrap, {
    scene: () => scene,
    api,
    onSelect: (id) => selected.push(id),
    run: async (p) => {
      await p;
    },
    schedule: (fn) => fn(),
  });
  view.setViewport({ scale: 1, tx: 0, ty: 0 });
  view.redraw();
}
const el = (sel: string) => wrap.querySelector(sel) as Element;

beforeEach(() => {
  scene = baseScene();
  make();
});

describe("dragging a Table", () => {
  it("moves a preview while dragging and sends one snapped, parent-relative move on release", async () => {
    const t = el('[data-id="t"] rect');
    t.dispatchEvent(ev("pointerdown", 50, 60));
    t.dispatchEvent(ev("pointermove", 90, 79)); // +40, +19 world units at scale 1
    await tick();
    expect(api.moveNode).not.toHaveBeenCalled(); // nothing is sent while the pointer is down
    expect(el('[data-id="t"]').getAttribute("transform")).toBe("translate(40 16)"); // the snapped preview
    t.dispatchEvent(ev("pointerup", 90, 79));
    await tick();
    expect(api.moveNode).toHaveBeenCalledTimes(1);
    expect(api.moveNode).toHaveBeenCalledWith("t", 56, 64, false);
    expect(api.endDrag).toHaveBeenCalledTimes(1);
  });

  it("is divided by the zoom: the same pointer travel moves less when zoomed in", async () => {
    view.setViewport({ scale: 2, tx: 0, ty: 0 });
    view.redraw();
    const t = el('[data-id="t"] rect');
    t.dispatchEvent(ev("pointerdown", 100, 100));
    t.dispatchEvent(ev("pointermove", 140, 100));
    t.dispatchEvent(ev("pointerup", 140, 100));
    await tick();
    expect(api.moveNode).toHaveBeenLastCalledWith("t", 40, 48, false);
  });

  it("treats a tiny wiggle as a click: selects, never moves", async () => {
    const t = el('[data-id="t"] rect');
    t.dispatchEvent(ev("pointerdown", 50, 60));
    t.dispatchEvent(ev("pointermove", 51, 60));
    t.dispatchEvent(ev("pointerup", 51, 60));
    await tick();
    expect(api.moveNode).not.toHaveBeenCalled();
    expect(api.endDrag).not.toHaveBeenCalled();
    expect(selected).toEqual(["t"]);
  });

  it("does not send a move for a drag that has not reached a new grid position", async () => {
    const t = el('[data-id="t"] rect');
    t.dispatchEvent(ev("pointerdown", 50, 60));
    t.dispatchEvent(ev("pointermove", 53, 61)); // past the 3 px threshold, still on the same grid lines
    await tick();
    expect(api.moveNode).not.toHaveBeenCalled();
  });
});

describe("a drag that goes wrong", () => {
  it("Escape cancels it: nothing is sent and the Table is back where it was", async () => {
    const t = el('[data-id="t"] rect');
    t.dispatchEvent(ev("pointerdown", 50, 60));
    t.dispatchEvent(ev("pointermove", 190, 160));
    expect(el('[data-id="t"]').getAttribute("transform")).not.toBeNull();
    wrap.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(el('[data-id="t"]').getAttribute("transform")).toBeNull();
    t.dispatchEvent(ev("pointerup", 190, 160));
    await tick();
    expect(api.moveNode).not.toHaveBeenCalled();
    expect(api.endDrag).not.toHaveBeenCalled();
  });

  it("a cancelled pointer (the window lost it) ends the drag without sending anything", async () => {
    const t = el('[data-id="t"] rect');
    t.dispatchEvent(ev("pointerdown", 50, 60));
    t.dispatchEvent(ev("pointermove", 190, 160));
    wrap.querySelector("svg")!.dispatchEvent(new MouseEvent("pointercancel", { bubbles: true }));
    t.dispatchEvent(ev("pointerup", 190, 160));
    await tick();
    expect(api.moveNode).not.toHaveBeenCalled();
    expect(el('[data-id="t"]').getAttribute("transform")).toBeNull();
  });

  it("a move the core refuses snaps the Table back instead of leaving it where it was dropped", async () => {
    wrap.replaceChildren();
    view = new CanvasView(wrap, {
      scene: () => scene,
      api,
      onSelect: () => {},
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
    view.setViewport({ scale: 1, tx: 0, ty: 0 });
    view.redraw();
    (api.moveNode as unknown as ReturnType<typeof vi.fn>).mockRejectedValueOnce(new Error("refused"));
    const t = el('[data-id="t"] rect');
    t.dispatchEvent(ev("pointerdown", 50, 60));
    t.dispatchEvent(ev("pointermove", 190, 160));
    t.dispatchEvent(ev("pointerup", 190, 160));
    await tick();
    expect(el('[data-id="t"]').getAttribute("transform")).toBeNull();
  });

  it("a drag that ends where it began changes nothing", async () => {
    const t = el('[data-id="t"] rect');
    t.dispatchEvent(ev("pointerdown", 50, 60));
    t.dispatchEvent(ev("pointermove", 90, 60));
    t.dispatchEvent(ev("pointermove", 50, 60)); // back
    t.dispatchEvent(ev("pointerup", 50, 60));
    await tick();
    expect(api.moveNode).not.toHaveBeenCalled();
    expect(el('[data-id="t"]').getAttribute("transform")).toBeNull();
  });
});

describe("dragging a Group header", () => {
  it("moves the Group's own entry, relative to its parent", async () => {
    const h = el('[data-id="g"] .hdr');
    h.dispatchEvent(ev("pointerdown", 300, 10));
    h.dispatchEvent(ev("pointermove", 340, 50));
    h.dispatchEvent(ev("pointerup", 340, 50));
    await tick();
    expect(api.moveNode).toHaveBeenLastCalledWith("g", 40, 40, false);
    expect(api.endDrag).toHaveBeenCalledTimes(1);
  });

  it("shows the Group and everything drawn inside it at the new place at once, with no command sent", async () => {
    scene = {
      ...scene,
      nodes: [
        ...scene.nodes,
        node({ id: "s", kind: "group", parent: "g", label: "Sub", x: 300, y: 48, w: 300, h: 200, rel_x: 300, rel_y: 48 }),
        node({ id: "u", parent: "s", label: "Deep", x: 316, y: 96, rel_x: 16, rel_y: 48 }),
        node({ id: "other", label: "Elsewhere", x: 820, y: 0, rel_x: 820, rel_y: 0 }),
      ],
    };
    view.redraw();
    const h = el('[data-id="g"] .hdr');
    h.dispatchEvent(ev("pointerdown", 300, 10));
    h.dispatchEvent(ev("pointermove", 340, 50)); // +40, +40
    const moved = (id: string) => el(`[data-id="${id}"]`).getAttribute("transform");
    expect(moved("g")).toBe("translate(40 40)");
    expect(moved("t")).toBe("translate(40 40)");
    expect(moved("s")).toBe("translate(40 40)");
    expect(moved("u")).toBe("translate(40 40)");
    expect(el(`[data-id="other"]`).getAttribute("transform")).toBeNull(); // not inside the Group
    // a redraw (a zoom, say) keeps the preview until the drag ends
    view.redraw();
    expect(moved("u")).toBe("translate(40 40)");
    expect(api.moveNode).not.toHaveBeenCalled();
  });

  it("pans, not moves, when the Group body is dragged", async () => {
    // a point inside the Group but not on its header or a Table
    wrap.querySelector("svg")!.dispatchEvent(ev("pointerdown", 600, 400));
    wrap.querySelector("svg")!.dispatchEvent(ev("pointermove", 650, 420));
    wrap.querySelector("svg")!.dispatchEvent(ev("pointerup", 650, 420));
    await tick();
    expect(api.moveNode).not.toHaveBeenCalled();
    expect(view.viewport.tx).toBe(50);
    expect(view.viewport.ty).toBe(20);
  });
});

describe("collapse and hide", () => {
  it("double-clicking a Group header collapses it; double-clicking a tile expands it", () => {
    el('[data-id="g"] .hdr').dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    expect(api.setCollapsed).toHaveBeenLastCalledWith("g", true);
    scene.nodes[0] = { ...scene.nodes[0], collapsed: true, w: 192, h: 96 };
    view.redraw();
    el('[data-id="g"] .body').dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    expect(api.setCollapsed).toHaveBeenLastCalledWith("g", false);
  });

  it("hides the selected Group from the on-canvas button", () => {
    const hide = wrap.querySelector<HTMLButtonElement>("[data-action=hide]")!;
    expect(hide.disabled).toBe(true);
    el('[data-id="g"] .hdr').dispatchEvent(ev("pointerdown", 300, 10));
    el('[data-id="g"] .hdr').dispatchEvent(ev("pointerup", 300, 10));
    expect(selected).toEqual(["g"]);
    expect(hide.disabled).toBe(false);
    hide.click();
    expect(api.setHidden).toHaveBeenCalledWith(["g"], true);
  });

  it("lists hidden Groups so they can be shown again", () => {
    scene = { ...scene, hidden: [{ id: "g2", kind: "group", label: "Audit" }] };
    view.redraw();
    const toggle = wrap.querySelector<HTMLButtonElement>("[data-action=hidden-list]")!;
    expect(toggle.textContent).toContain("1");
    toggle.click();
    const show = wrap.querySelector<HTMLButtonElement>("[data-show=g2]")!;
    expect(wrap.textContent).toContain("Audit");
    show.click();
    expect(api.setHidden).toHaveBeenCalledWith(["g2"], false);
  });
});

describe("Fields level", () => {
  it("loads Field rows for the Tables in view when zoomed in far enough, and draws them", async () => {
    view.setViewport({ scale: 1, tx: 0, ty: 0 });
    view.redraw();
    await tick();
    expect(api.tableFields).toHaveBeenCalledWith(["t"]);
    expect(wrap.textContent).toContain("string(20)");
  });

  it("forgets Field rows when the scene changes", async () => {
    view.redraw();
    await tick();
    expect(api.tableFields).toHaveBeenCalledTimes(1);
    scene = { ...scene }; // a new scene arrives after a change event
    view.sceneChanged();
    await tick();
    expect(api.tableFields).toHaveBeenCalledTimes(2);
  });
});

describe("title behaviour on the canvas", () => {
  it("shows the stats overlay with what was drawn", () => {
    expect(wrap.querySelector(".canvas-stats")!.textContent).toContain("2 nodes");
  });
});

describe("hovering a link", () => {
  const details = {
    kind: "fk",
    name: "fk_x",
    from: { id: "t", label: "Invoice", kind: "table", role: "child", columns: ["customer_id"] },
    to: { id: "t2", label: "Customer", kind: "table", role: "parent", columns: ["id"] },
    on_delete: "cascade",
    on_update: null,
    relationship: "one-to-many",
    optional: false,
  };
  const svg = () => wrap.querySelector("svg") as SVGSVGElement;
  const tip = () => wrap.querySelector(".link-tip") as HTMLElement;

  beforeEach(() => {
    scene = {
      ...baseScene(),
      nodes: [...baseScene().nodes, node({ id: "t2", parent: "g", label: "Customer", x: 500, y: 48, anchor_x: 500, anchor_y: 48, rel_x: 500, rel_y: 48 })],
      links: [{ from: "t", to: "t2", kind: "fk", name: "fk_x", cardinality: "many" }],
    };
    api.linkDetails = vi.fn(async () => details);
    view.redraw();
  });

  it("explains the link in a tooltip and outlines it, asking the core once", async () => {
    // the line runs centre to centre at y = 88; x = 354 is in the gap between the tables
    svg().dispatchEvent(ev("pointermove", 354, 90));
    await tick();
    expect(tip().hidden).toBe(false);
    expect(tip().textContent).toContain("Foreign key fk_x");
    expect(tip().textContent).toContain("Child: Invoice (customer_id)");
    expect(tip().textContent).toContain("Parent: Customer (id)");
    expect(wrap.querySelectorAll("g.link.hover").length).toBe(1);
    svg().dispatchEvent(ev("pointermove", 360, 89));
    await tick();
    expect(api.linkDetails).toHaveBeenCalledTimes(1);
    expect(api.linkDetails).toHaveBeenCalledWith("t", "t2", "fk", "fk_x");
  });

  it("goes away when the pointer leaves the line", async () => {
    svg().dispatchEvent(ev("pointermove", 354, 90));
    await tick();
    svg().dispatchEvent(ev("pointermove", 354, 300));
    expect(tip().hidden).toBe(true);
    expect(wrap.querySelector("g.link.hover")).toBeNull();
  });

  it("does not show while the pointer is over a Table", async () => {
    el('[data-id="t"] rect').dispatchEvent(ev("pointermove", 100, 88));
    await tick();
    expect(tip().hidden).toBe(true);
  });

  it("writes the Table names as text, never as markup", async () => {
    api.linkDetails = vi.fn(async () => ({ ...details, from: { ...details.from, label: "<img src=x onerror=alert(1)>" } }));
    svg().dispatchEvent(ev("pointermove", 354, 90));
    await tick();
    expect(tip().querySelector("img")).toBeNull();
    expect(tip().textContent).toContain("<img src=x");
  });

  it("stays quiet when the core cannot explain the link", async () => {
    api.linkDetails = vi.fn(async () => {
      throw new Error("gone");
    });
    svg().dispatchEvent(ev("pointermove", 354, 90));
    await tick();
    expect(tip().hidden).toBe(true);
  });
});

describe("tool rail", () => {
  it("is a vertical toolbar of icon buttons, each with a tooltip and an accessible name", () => {
    const rail = wrap.querySelector(".tool-rail")!;
    expect(rail.getAttribute("aria-orientation")).toBe("vertical");
    const buttons = [...rail.querySelectorAll<HTMLButtonElement>("button")];
    expect(buttons.length).toBeGreaterThanOrEqual(4);
    for (const b of buttons) {
      expect(b.querySelector("svg.ico"), b.dataset.action).not.toBeNull();
      expect(b.getAttribute("data-tip"), b.dataset.action).toBeTruthy();
      expect(b.getAttribute("aria-label")).toBe(b.getAttribute("data-tip"));
      expect(b.textContent?.trim() ?? "").toBe("");
    }
  });

  it("says what the collapse button will do for the selected Group", () => {
    const b = wrap.querySelector<HTMLButtonElement>("[data-action=collapse]")!;
    el('[data-id="g"] .hdr').dispatchEvent(ev("pointerdown", 300, 10));
    el('[data-id="g"] .hdr').dispatchEvent(ev("pointerup", 300, 10));
    expect(b.getAttribute("data-tip")).toBe("Collapse the selected group");
    scene.nodes[0] = { ...scene.nodes[0], collapsed: true, w: 192, h: 96 };
    view.redraw();
    expect(b.getAttribute("data-tip")).toBe("Expand the selected group");
  });
});

describe("Table comment popup", () => {
  const POP_DELAY = 400;
  const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
  let comment: string | null;
  let pops: boolean[];

  function withComments() {
    comment = "Holds **invoices**. Total: $a^2$";
    pops = [];
    api.objectDetails = vi.fn(async () => ({ comment })) as never;
    wrap.replaceChildren(); // a fresh canvas, with the comment API
    view = new CanvasView(wrap, {
      scene: () => scene,
      api,
      onSelect: () => {},
      onCommentPopups: (on) => pops.push(on),
      run: async (p) => {
        await p;
      },
      schedule: (fn) => fn(),
    });
    view.setViewport({ scale: 1, tx: 0, ty: 0 });
    view.redraw();
  }
  const pop = () => wrap.querySelector<HTMLElement>(".comment-pop")!;
  const over = (id: string) => el(`[data-id="${id}"] rect`).dispatchEvent(ev("pointermove", 60, 70));

  it("renders the comment as Markdown (with maths) after the pointer rests on a Table", async () => {
    make();
    withComments();
    over("t");
    expect(pop().hidden).toBe(true); // not at once
    await wait(POP_DELAY);
    expect(pop().hidden).toBe(false);
    expect(pop().querySelector("strong")?.textContent).toBe("invoices");
    expect(pop().querySelector(".katex")).not.toBeNull();
  });

  it("does not pop up for a Group, for an empty comment, or when moving away first", async () => {
    make();
    withComments();
    over("g");
    await wait(POP_DELAY);
    expect(pop().hidden).toBe(true);
    comment = "  ";
    view.redraw();
    over("t");
    await wait(POP_DELAY);
    expect(pop().hidden).toBe(true);
    comment = "later";
    scene = { ...scene }; // a new scene: comments are asked for again
    view.redraw();
    over("t");
    el("svg#canvas").dispatchEvent(new MouseEvent("pointerleave"));
    await wait(POP_DELAY);
    expect(pop().hidden).toBe(true);
  });

  it("is on by default and the button turns it off and on, telling the app", async () => {
    make();
    withComments();
    const btn = wrap.querySelector<HTMLButtonElement>("[data-action=comment-popups]")!;
    expect(view.commentPopups).toBe(true);
    expect(btn.getAttribute("aria-pressed")).toBe("true");
    btn.click();
    expect(view.commentPopups).toBe(false);
    expect(btn.getAttribute("aria-pressed")).toBe("false");
    expect(btn.getAttribute("data-tip")).toContain("off");
    over("t");
    await wait(POP_DELAY);
    expect(pop().hidden).toBe(true);
    btn.click();
    expect(pops).toEqual([false, true]);
  });
});
