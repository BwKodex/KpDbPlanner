import { describe, expect, it } from "vitest";
import { GRID, snap, dragPosition } from "./drag";

describe("dragging", () => {
  it("snaps to the 8-unit grid, to the nearest line, also for negatives", () => {
    expect(GRID).toBe(8);
    expect(snap(0)).toBe(0);
    expect(snap(3)).toBe(0);
    expect(snap(4)).toBe(8);
    expect(snap(13)).toBe(16);
    expect(snap(-3)).toBe(0);
    expect(snap(-5)).toBe(-8);
    expect(Object.is(snap(-3), 0)).toBe(true); // never -0 in a Layout file
  });

  it("moves the relative position by the pointer delta in world units, snapped", () => {
    // pointer moved 50 screen px right and 20 down at zoom 0.5: 100 and 40 world units
    const p = dragPosition({ rel: { x: 16, y: 24 }, from: { x: 10, y: 10 }, to: { x: 60, y: 30 }, scale: 0.5 });
    expect(p).toEqual({ x: 120, y: 64 });
  });

  it("does not move for a sub-grid wiggle", () => {
    const p = dragPosition({ rel: { x: 16, y: 24 }, from: { x: 0, y: 0 }, to: { x: 2, y: -2 }, scale: 1 });
    expect(p).toEqual({ x: 16, y: 24 });
  });
});
