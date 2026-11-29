import { describe, expect, it } from "vitest";
import { titlePlacement, TITLE_CENTRED_BELOW, TITLE_CORNER_ABOVE } from "./title";

const rect = { x: 100, y: 200, w: 1000, h: 800 };
const at = (scale: number, extra = {}, r = rect) =>
  titlePlacement({ rect: r, scale, text: "Billing  120", ...extra });

describe("Group title placement", () => {
  it("is large and in the middle when the contents are too small to read", () => {
    // a 20,000 x 16,000 unit Group is 400 x 320 px at this zoom
    const big = { x: 100, y: 200, w: 20000, h: 16000 };
    const p = at(0.02, {}, big);
    expect(p.t).toBe(0);
    // text is centred horizontally and vertically in the box
    expect(p.x + p.width / 2).toBeCloseTo(big.x + big.w / 2, 5);
    expect(p.y).toBeGreaterThan(big.y + big.h / 3);
    expect(p.y).toBeLessThan(big.y + (2 * big.h) / 3);
    // large: well above a normal 14 px caption
    expect(p.size * 0.02).toBeGreaterThan(20);
  });

  it("sits top-left, at a readable size, once zoomed in", () => {
    const p = at(1.5);
    expect(p.t).toBe(1);
    expect(p.x).toBeCloseTo(rect.x + 8, 5);
    expect(p.y).toBeLessThan(rect.y + 32);
    expect(p.size * 1.5).toBeCloseTo(14, 0);
  });

  it("moves smoothly in between: position and size change monotonically with zoom", () => {
    const scales = [];
    for (let s = TITLE_CENTRED_BELOW; s <= TITLE_CORNER_ABOVE; s += 0.01) scales.push(s);
    const ps = scales.map((s) => at(s));
    for (let i = 1; i < ps.length; i++) {
      expect(ps[i].t).toBeGreaterThanOrEqual(ps[i - 1].t);
      expect(ps[i].y).toBeLessThanOrEqual(ps[i - 1].y + rect.h * 0.01);
      expect(ps[i].x).toBeLessThanOrEqual(ps[i - 1].x + rect.w * 0.01);
    }
    // no jumps: neighbouring zoom steps move the title less than 10% of the box
    for (let i = 1; i < ps.length; i++) {
      expect(Math.abs(ps[i].x - ps[i - 1].x)).toBeLessThan(rect.w * 0.1);
      expect(Math.abs(ps[i].y - ps[i - 1].y)).toBeLessThan(rect.h * 0.1);
    }
    expect(ps[0].t).toBe(0);
    expect(ps[ps.length - 1].t).toBeGreaterThan(0.99);
  });

  it("stays top-left for a Group that mostly contains other readable Groups", () => {
    expect(at(0.02, { container: true }, rect).t).toBe(1);
  });

  it("never lets a centred title overflow a narrow box", () => {
    const p = titlePlacement({
      rect: { x: 0, y: 0, w: 120, h: 400 },
      scale: 0.02,
      text: "A very long Group name  12",
    });
    expect(p.width).toBeLessThanOrEqual(120 * 0.9 + 1e-9);
  });
});
