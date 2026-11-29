import { describe, expect, it } from "vitest";
import { detailLevel, LEVEL_THRESHOLDS, linksVisible } from "./lod";

describe("semantic zoom levels", () => {
  it("shows Groups only, then table boxes, then names, then Fields as the scale grows", () => {
    expect(detailLevel(0.01)).toBe("groups");
    expect(detailLevel(0.069)).toBe("groups");
    expect(detailLevel(0.07)).toBe("boxes");
    expect(detailLevel(0.2)).toBe("boxes");
    expect(detailLevel(0.22)).toBe("names");
    expect(detailLevel(0.5)).toBe("names");
    expect(detailLevel(0.55)).toBe("fields");
    expect(detailLevel(4)).toBe("fields");
  });

  it("draws links only when zoomed in far enough to be useful", () => {
    expect(linksVisible(0.1)).toBe(false);
    expect(linksVisible(LEVEL_THRESHOLDS.links)).toBe(true);
    expect(linksVisible(2)).toBe(true);
  });
});
