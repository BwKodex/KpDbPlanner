// The page must not scroll by itself. The bug this guards against only shows
// in a real WebView (an invisible tooltip past the right edge widened the
// page by 11 px in WKWebView), so these check the rules that prevent it.
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

// CRLF on a Windows checkout: the rules below are matched with `\n`
const css = readFileSync("frontend/src/style.css", "utf8").replace(/\r\n/g, "\n");
const rule = (selector: string) => {
  const i = css.indexOf(selector + " {");
  expect(i, `${selector} rule`).toBeGreaterThanOrEqual(0);
  return css.slice(i, css.indexOf("}", i));
};

describe("page layout", () => {
  it("never scrolls the page itself", () => {
    expect(rule("html,\nbody")).toContain("overflow: hidden");
  });
  it("takes hidden toolbar tooltips out of layout (display:none, not just invisible)", () => {
    expect(rule("#toolbar [data-tip]::after")).toContain("display: none");
    expect(rule("#toolbar [data-tip]:hover::after,\n#toolbar [data-tip]:focus-visible::after,\n#toolbar [data-tip]:has(input:focus-visible)::after")).toContain("display: block");
  });
  it("ends the right-hand tooltips at their button's right edge", () => {
    const r = rule(".tb-group.end .tb-btn::after");
    expect(r).toContain("right: 0");
    expect(r).toContain("left: auto");
  });
});
