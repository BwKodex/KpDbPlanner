import { describe, expect, it } from "vitest";
import { PRINT_CSS } from "./style";

/** The declarations of the rule whose selector contains `selector`. */
function rule(selector: string): string {
  const i = PRINT_CSS.indexOf(selector);
  expect(i, `rule ${selector}`).toBeGreaterThanOrEqual(0);
  return PRINT_CSS.slice(PRINT_CSS.indexOf("{", i) + 1, PRINT_CSS.indexOf("}", i));
}

describe("print themes", () => {
  it("has a greyscale page style whose colour variables are all greys", () => {
    const body = rule('.print-page[data-print-theme="greyscale"]');
    const hex = [...body.matchAll(/#([0-9a-f]{6})\b/gi)].map((m) => m[1]);
    expect(hex.length).toBeGreaterThan(8);
    for (const h of hex) {
      expect(h.slice(0, 2) === h.slice(2, 4) && h.slice(2, 4) === h.slice(4, 6), `#${h} is not grey`).toBe(true);
    }
    // the band is a translucent grey too
    expect(body).toMatch(/--band:\s*rgba\((\d+), \1, \1,/);
  });

  it("also drops the colour of Group colour overrides drawn by the scene", () => {
    expect(rule('.print-page[data-print-theme="greyscale"]')).toContain("filter: grayscale(1)");
  });

  it("keeps a white paper for greyscale (it is the paper-friendly one)", () => {
    expect(rule('.print-page[data-print-theme="greyscale"]')).toMatch(/--bg:\s*#ffffff/i);
  });
});
