import { describe, expect, it } from "vitest";
import {
  fitBounds,
  initialViewport,
  panBy,
  toScreen,
  toWorld,
  zoomAt,
  MAX_ZOOM,
  MIN_ZOOM,
} from "./viewport";

describe("viewport", () => {
  it("keeps the world point under the cursor fixed while zooming", () => {
    const v0 = panBy(initialViewport(), 40, 25);
    const cursor = { x: 300, y: 200 };
    const before = toWorld(v0, cursor);
    const v1 = zoomAt(v0, cursor, 2);
    expect(v1.scale).toBeCloseTo(2);
    const after = toScreen(v1, before);
    expect(after.x).toBeCloseTo(cursor.x);
    expect(after.y).toBeCloseTo(cursor.y);
  });

  it("clamps zoom to its limits", () => {
    expect(zoomAt(initialViewport(), { x: 0, y: 0 }, 1e9).scale).toBe(MAX_ZOOM);
    expect(zoomAt(initialViewport(), { x: 0, y: 0 }, 1e-9).scale).toBe(MIN_ZOOM);
  });

  it("pans in screen pixels", () => {
    const v = panBy(initialViewport(), 10, -5);
    expect(toScreen(v, { x: 0, y: 0 })).toEqual({ x: 10, y: -5 });
  });

  it("fits bounds into a window with a margin, centred", () => {
    const v = fitBounds({ x: 100, y: 100, w: 400, h: 200 }, { w: 1000, h: 800 }, 50);
    // width limits: (1000 - 100) / 400 = 2.25
    expect(v.scale).toBeCloseTo(2.25);
    const centre = toScreen(v, { x: 300, y: 200 });
    expect(centre.x).toBeCloseTo(500);
    expect(centre.y).toBeCloseTo(400);
  });

  it("fits an empty scene to the initial viewport", () => {
    expect(fitBounds(null, { w: 100, h: 100 }, 10)).toEqual(initialViewport());
  });
});
