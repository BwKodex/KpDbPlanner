// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import type { ArrangeOutcome } from "../generated/ArrangeOutcome";
import { render } from "./dialog";
import { ArrangeFlow, type ArrangeApi } from "./flow";

function setup() {
  const calls: string[] = [];
  let finish: (o: ArrangeOutcome) => void = () => {};
  const api: ArrangeApi = {
    arrange: (r) => {
      calls.push(`arrange ${JSON.stringify(r)}`);
      return new Promise((res) => (finish = res));
    },
    cancel: async () => {
      calls.push("cancel");
    },
    onProgress: async () => () => {},
  };
  const el = document.createElement("div");
  document.body.appendChild(el);
  const host = {
    flow: undefined as unknown as ArrangeFlow,
    el,
    selectedGroup: () => ({ id: "g00", label: "Sales" }),
    groupById: (id: string) => ({ id, label: id }),
    tableCount: () => 5000,
  };
  host.flow = new ArrangeFlow(api, () => render(host));
  return { host, el, calls, finish: (o: ArrangeOutcome) => finish(o) };
}

const click = (el: HTMLElement, sel: string) => (el.querySelector(sel) as HTMLElement).click();

describe("arrange dialog", () => {
  it("is hidden until opened, asks first and Cancel changes nothing", () => {
    const s = setup();
    render(s.host);
    expect(s.el.hidden).toBe(true);
    s.host.flow.open({ id: "g00", label: "Sales" });
    expect(s.el.hidden).toBe(false);
    expect(s.el.textContent).toContain("Sales");
    click(s.el, '[data-act="cancel"]');
    expect(s.el.hidden).toBe(true);
    expect(s.calls).toEqual([]);
  });

  it("the keep-existing option and Arrange send the chosen request; Cancel stops while running", async () => {
    const s = setup();
    s.host.flow.open(null);
    (s.el.querySelector("#arrange-keep") as HTMLInputElement).click();
    click(s.el, '[data-act="confirm"]');
    expect(s.calls).toEqual([`arrange {"group":null,"keep_existing":true}`]);
    expect(s.el.querySelector("progress")).not.toBeNull();
    click(s.el, '[data-act="cancel"]');
    expect(s.calls[1]).toBe("cancel");
    s.finish({ status: "cancelled", entries: 0, event: null, notice: "Arranging was cancelled; nothing changed.", overlaps: [], parent: null });
    await Promise.resolve();
    await Promise.resolve();
    expect(s.el.textContent).toContain("nothing changed");
  });

  it("a stale result shows the notice with Run again", async () => {
    const s = setup();
    s.host.flow.open(null);
    click(s.el, '[data-act="confirm"]');
    s.finish({ status: "stale", entries: 0, event: null, notice: "The Project changed", overlaps: [], parent: null });
    await Promise.resolve();
    await Promise.resolve();
    expect(s.el.textContent).toContain("The Project changed");
    expect(s.el.querySelector('[data-act="rerun"]')).not.toBeNull();
  });
});
