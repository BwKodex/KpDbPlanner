// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { renderMarkdown } from "./render";
import { hydrateMermaid, type MermaidLike } from "./mermaid";

function view(src: string): HTMLElement {
  const d = document.createElement("div");
  d.innerHTML = renderMarkdown(src);
  return d;
}

const DIAGRAM = "```mermaid\ngraph TD\n  A-->B\n```\n";

function fake(overrides: Partial<MermaidLike> = {}): MermaidLike {
  return {
    initialize: vi.fn(),
    parse: vi.fn(async () => ({})),
    render: vi.fn(async (id: string) => ({ svg: `<svg id="${id}" onload="alert(1)"><g/></svg>` })),
    ...overrides,
  };
}

describe("hydrateMermaid", () => {
  it("does not load the library when there is no Mermaid block", async () => {
    const load = vi.fn(async () => fake());
    await hydrateMermaid(view("just *text*\n\n```js\nlet a\n```"), load);
    expect(load).not.toHaveBeenCalled();
  });

  it("renders a valid block in strict mode and sanitises the SVG", async () => {
    const m = fake();
    const root = view(DIAGRAM);
    await hydrateMermaid(root, async () => m);
    expect(m.initialize).toHaveBeenCalledWith(expect.objectContaining({ securityLevel: "strict", startOnLoad: false }));
    expect(root.querySelector("svg")).not.toBeNull();
    expect(root.querySelector("[onload]")).toBeNull();
    expect(root.querySelector("pre.mermaid-block")).toBeNull();
  });

  it("keeps showing the source when the diagram is invalid", async () => {
    const m = fake({ parse: vi.fn(async () => Promise.reject(new Error("Parse error on line 1"))) });
    const root = view("```mermaid\nnot a diagram\n```");
    await hydrateMermaid(root, async () => m);
    const block = root.querySelector("pre.mermaid-block")!;
    expect(block.textContent).toContain("not a diagram");
    expect(block.getAttribute("data-mermaid")).toBe("error");
    expect(root.querySelector(".mermaid-error")?.textContent).toContain("Parse error");
    expect(root.querySelector("svg")).toBeNull();
  });

  it("keeps the source when the library itself cannot load", async () => {
    const root = view(DIAGRAM);
    await hydrateMermaid(root, async () => Promise.reject(new Error("no chunk")));
    expect(root.querySelector("pre.mermaid-block")?.textContent).toContain("A-->B");
  });

  it("renders a diagram with the real bundled library, or shows its source", async () => {
    const root = view(DIAGRAM + "\n```mermaid\nthis is not mermaid\n```");
    await hydrateMermaid(root);
    // jsdom cannot measure text, so the real renderer may fall back; either way
    // the author's source must never be lost.
    const blocks = Array.from(root.querySelectorAll("pre.mermaid-block"));
    const svgs = root.querySelectorAll("svg");
    expect(blocks.length + svgs.length).toBeGreaterThanOrEqual(2);
    expect(blocks.some((b) => b.textContent?.includes("this is not mermaid"))).toBe(true);
  }, 30000);
});
