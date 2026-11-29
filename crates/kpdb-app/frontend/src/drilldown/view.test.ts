// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { DrillDown } from "../generated/DrillDown";
import { DrillView } from "./view";

const root: DrillDown = {
  group: null,
  crumbs: [],
  items: [
    { id: "billing", kind: "group", label: "Billing", count: 3 },
    { id: "audit", kind: "table", label: "Audit log", count: null },
  ],
};
const billing: DrillDown = {
  group: "billing",
  crumbs: [{ id: "billing", label: "Billing" }],
  items: [{ id: "invoice", kind: "table", label: "Invoice", count: null }],
};
const pages: Record<string, DrillDown> = { "": root, billing };

let el: HTMLElement;
let onSelect: ReturnType<typeof vi.fn>;
let view: DrillView;
const tick = () => new Promise((r) => setTimeout(r, 0));
const rows = () => [...el.querySelectorAll<HTMLElement>("li[data-id]")];
const crumbs = () => [...el.querySelectorAll<HTMLElement>(".crumb")].map((c) => c.textContent);

beforeEach(() => {
  document.body.innerHTML = '<div id="d"></div>';
  el = document.getElementById("d")!;
  onSelect = vi.fn();
  view = new DrillView(el, {
    api: { drillDown: async (g) => pages[g ?? ""] },
    onSelect,
    run: async (p) => {
      await p;
    },
  });
});

describe("DrillView", () => {
  it("lists a Group's children in the order the core gives, under a Project crumb", async () => {
    await view.show(null);
    expect(rows().map((r) => r.dataset.id)).toEqual(["billing", "audit"]);
    expect(crumbs()).toEqual(["Project"]);
  });

  it("enters a Group from its row and leaves through a breadcrumb", async () => {
    await view.show(null);
    el.querySelector<HTMLElement>('li[data-id="billing"] .enter')!.click();
    await tick();
    expect(view.group).toBe("billing");
    expect(rows().map((r) => r.dataset.id)).toEqual(["invoice"]);
    expect(crumbs()).toEqual(["Project", "Billing"]);
    el.querySelectorAll<HTMLElement>(".crumb")[0].click();
    await tick();
    expect(view.group).toBeNull();
    expect(rows()).toHaveLength(2);
  });

  it("selecting a row reports the id and marks it", async () => {
    await view.show(null);
    rows()[1].click();
    expect(onSelect).toHaveBeenCalledWith("audit");
    expect(rows()[1].classList.contains("selected")).toBe(true);
    view.setSelected("billing");
    expect(rows()[0].classList.contains("selected")).toBe(true);
    expect(rows()[1].classList.contains("selected")).toBe(false);
  });

  it("falls back to the root when the shown Group no longer exists", async () => {
    const api = {
      drillDown: vi.fn(async (g: string | null) => {
        if (g === "gone") throw { diagnostics: [{ code: "KP1650", message: "no Group" }] };
        return root;
      }),
    };
    const v = new DrillView(el, { api, onSelect, run: async (p) => void (await p) });
    await v.show("gone");
    expect(v.group).toBeNull();
    expect(rows()).toHaveLength(2);
  });

  it("writes names as text, never markup", async () => {
    const evil: DrillDown = { ...root, items: [{ id: "x", kind: "table", label: "<img src=x onerror=1>", count: null }] };
    const v = new DrillView(el, { api: { drillDown: async () => evil }, onSelect, run: async (p) => void (await p) });
    await v.show(null);
    expect(el.querySelector("img")).toBeNull();
  });
});
