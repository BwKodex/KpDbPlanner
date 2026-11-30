// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { SceneNode } from "../../generated/SceneNode";
import type { BulkActions } from "./hooks";
import { SelectionBar } from "./selectionBar";

const node = (id: string, kind: string, collapsed = false): SceneNode =>
  ({ id, kind, label: id, collapsed }) as SceneNode;

let host: HTMLElement;
let bulk: BulkActions & Record<string, ReturnType<typeof vi.fn>>;
let api: { setHidden: ReturnType<typeof vi.fn>; setCollapsedMany: ReturnType<typeof vi.fn> };
let bar: SelectionBar;
const groups = [{ id: "sales", label: "Sales" }, { id: "billing", label: "Billing" }];

beforeEach(() => {
  host = document.createElement("div");
  document.body.replaceChildren(host);
  bulk = { moveTo: vi.fn(), setProperty: vi.fn(), remove: vi.fn() } as never;
  api = { setHidden: vi.fn(async () => undefined), setCollapsedMany: vi.fn(async () => undefined) };
  bar = new SelectionBar(host, { bulk, api, run: async (p) => void (await p) });
});

const btn = (a: string) => host.querySelector(`[data-action='${a}']`) as HTMLButtonElement;

describe("the selection bar", () => {
  it("is hidden until two or more are selected", () => {
    bar.update([node("a", "table")], groups);
    expect(host.hidden).toBe(true);
    bar.update([node("a", "table"), node("b", "table")], groups);
    expect(host.hidden).toBe(false);
    expect(host.textContent).toContain("2 selected");
  });

  it("hides, collapses and deletes the whole selection", () => {
    bar.update([node("a", "table"), node("g", "group")], groups);
    btn("bulk-hide").click();
    expect(api.setHidden).toHaveBeenCalledWith(["a", "g"], true);
    btn("bulk-collapse").click();
    expect(api.setCollapsedMany).toHaveBeenCalledWith(["a", "g"], true);
    btn("bulk-delete").click();
    expect(bulk.remove).toHaveBeenCalledWith(["a", "g"]);
  });

  it("moves Objects to the chosen Group", () => {
    bar.update([node("a", "table"), node("b", "view")], groups);
    (host.querySelector("[data-key='bulk-group']") as HTMLSelectElement).value = "billing";
    btn("bulk-move").click();
    expect(bulk.moveTo).toHaveBeenCalledWith(["a", "b"], "billing");
  });

  it("moves to the project root when asked", () => {
    bar.update([node("a", "table"), node("b", "table")], groups);
    (host.querySelector("[data-key='bulk-group']") as HTMLSelectElement).value = "";
    btn("bulk-move").click();
    expect(bulk.moveTo).toHaveBeenCalledWith(["a", "b"], null);
  });

  it("sets one shared property on all of them, and an empty value removes it", () => {
    bar.update([node("a", "table"), node("b", "table")], groups);
    (host.querySelector("[data-key='bulk-value']") as HTMLInputElement).value = "reviewed";
    btn("bulk-set").click();
    expect(bulk.setProperty).toHaveBeenCalledWith(["a", "b"], "comment", "reviewed");
    (host.querySelector("[data-key='bulk-value']") as HTMLInputElement).value = "";
    btn("bulk-set").click();
    expect(bulk.setProperty).toHaveBeenLastCalledWith(["a", "b"], "comment", null);
  });

  it("offers move and set-property only for Objects, not Groups", () => {
    bar.update([node("a", "table"), node("g", "group")], groups);
    expect(btn("bulk-move").disabled).toBe(true);
    expect(btn("bulk-set").disabled).toBe(true);
    bar.update([node("a", "table"), node("b", "table")], groups);
    expect(btn("bulk-move").disabled).toBe(false);
  });

  it("offers Expand when everything selected is collapsed", () => {
    bar.update([node("a", "group", true), node("b", "group", true)], groups);
    expect(btn("bulk-collapse").textContent).toBe("Expand");
    btn("bulk-collapse").click();
    expect(api.setCollapsedMany).toHaveBeenCalledWith(["a", "b"], false);
  });
});
