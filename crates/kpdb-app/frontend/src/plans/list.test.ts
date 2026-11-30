// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { VirtualList, visibleRange } from "./list";

describe("visibleRange", () => {
  it("returns the rows in view plus an overscan, clamped to the list", () => {
    expect(visibleRange(0, 200, 20, 1000, 2)).toEqual({ start: 0, end: 12 });
    expect(visibleRange(2000, 200, 20, 1000, 2)).toEqual({ start: 98, end: 112 });
    expect(visibleRange(19800, 200, 20, 1000, 2)).toEqual({ start: 988, end: 1000 });
    expect(visibleRange(0, 200, 20, 0, 2)).toEqual({ start: 0, end: 0 });
  });
});

describe("VirtualList", () => {
  const make = (n: number) => {
    const host = document.createElement("div");
    const list = new VirtualList<number>(host, {
      rowHeight: 24,
      viewportHeight: () => 480,
      render: (item, el) => {
        el.textContent = `row ${item}`;
      },
    });
    list.setItems(Array.from({ length: n }, (_, i) => i));
    return { host, list };
  };

  it("keeps the DOM small however long the list is", () => {
    const { host } = make(5000);
    const rows = host.querySelectorAll(".vrow");
    expect(rows.length).toBeLessThan(60);
    expect(rows.length).toBeGreaterThan(15);
    // the scroll height still reflects all 5,000 rows
    expect((host.querySelector(".vspacer") as HTMLElement).style.height).toBe(`${5000 * 24}px`);
  });

  it("draws the rows around the scroll position when scrolled", () => {
    const { host, list } = make(5000);
    list.scrollTo(24 * 2500);
    const texts = [...host.querySelectorAll(".vrow")].map((r) => r.textContent);
    expect(texts).toContain("row 2500");
    expect(texts).not.toContain("row 0");
    expect(host.querySelectorAll(".vrow").length).toBeLessThan(60);
  });

  it("redraws on a scroll event", () => {
    const { host } = make(5000);
    host.scrollTop = 24 * 4000;
    host.dispatchEvent(new Event("scroll"));
    expect([...host.querySelectorAll(".vrow")].map((r) => r.textContent)).toContain("row 4000");
  });

  it("shows nothing for an empty list", () => {
    const { host } = make(0);
    expect(host.querySelectorAll(".vrow").length).toBe(0);
  });
});
