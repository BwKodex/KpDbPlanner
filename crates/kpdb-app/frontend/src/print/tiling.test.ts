import { describe, expect, it } from "vitest";
import { detailLevel } from "../canvas/lod";
import { pageLayout, smallestTextPt, suggestedScale, tileGrid } from "./tiling";

describe("page layout", () => {
  it("knows A4, A3 and Letter in CSS px (96 per inch), either orientation", () => {
    expect(pageLayout("A4", "portrait").page).toEqual({ w: 794, h: 1123 });
    expect(pageLayout("A4", "landscape").page).toEqual({ w: 1123, h: 794 });
    expect(pageLayout("A3", "portrait").page).toEqual({ w: 1123, h: 1587 });
    expect(pageLayout("Letter", "portrait").page).toEqual({ w: 816, h: 1056 });
  });

  it("keeps a content area inside the margins, above the footer band", () => {
    const l = pageLayout("A4", "portrait");
    expect(l.content.x).toBeGreaterThan(0);
    expect(l.content.x + l.content.w).toBeLessThan(l.page.w);
    expect(l.content.y + l.content.h).toBeLessThanOrEqual(l.footer.y);
    expect(l.footer.y + l.footer.h).toBeLessThanOrEqual(l.page.h);
  });
});

describe("tile grid", () => {
  const content = { w: 500, h: 500 };
  it("overlaps neighbouring tiles by the given paper distance", () => {
    const g = tileGrid({ bounds: { x: 0, y: 0, w: 1000, h: 1000 }, scale: 1, content, overlap: 50 });
    expect(g.cols).toBe(3); // steps of 450: 0, 450, 900 cover 1000
    expect(g.rows).toBe(3);
    expect(g.tiles[1]).toMatchObject({ col: 1, row: 0, x: 450, y: 0, w: 500, h: 500 });
  });

  it("measures the overlap in paper px, so world size shrinks as scale grows", () => {
    const g = tileGrid({ bounds: { x: 0, y: 0, w: 1000, h: 100 }, scale: 2, content, overlap: 50 });
    // a tile covers 250 world units, of which 25 overlap: step 225
    expect(g.tiles[1].x).toBe(225);
    expect(g.tiles[0].w).toBe(250);
    expect(g.cols).toBe(5);
  });

  it("is one page when the bounds fit, even if exactly full", () => {
    const g = tileGrid({ bounds: { x: 5, y: 5, w: 500, h: 500 }, scale: 1, content, overlap: 50 });
    expect(g.tiles.length).toBe(1);
    expect(g.tiles[0].x).toBe(5);
  });
});

describe("suggested scale", () => {
  it("makes the smallest printed text at least 10 pt for both detail levels", () => {
    for (const d of ["boxes", "fields"] as const) {
      expect(smallestTextPt(suggestedScale(d))).toBeGreaterThanOrEqual(10);
    }
  });

  it("is the smallest such scale for Fields: a hair lower and text drops under 10 pt", () => {
    expect(smallestTextPt(suggestedScale("fields") - 0.01)).toBeLessThan(10);
  });

  it("matches the worked value: 10 px type labels need 134%", () => {
    expect(suggestedScale("fields")).toBe(1.34);
  });

  it("draws the level it was asked for", () => {
    expect(detailLevel(suggestedScale("boxes"))).toBe("boxes");
    expect(detailLevel(suggestedScale("fields"))).toBe("fields");
  });

  it("warns that names-only scales print text under 10 pt", () => {
    expect(smallestTextPt(0.3)).toBeLessThan(10); // 13 px names at 30%
    expect(smallestTextPt(0.1)).toBeGreaterThanOrEqual(10); // only Group titles, which stay 14 px
  });
});
