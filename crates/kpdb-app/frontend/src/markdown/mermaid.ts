// Turns the `pre.mermaid-block` placeholders produced by `renderMarkdown` into
// diagrams. The Mermaid library is bundled (no CDN) and loaded with a dynamic
// import only when a block is actually present, so Projects without diagrams
// never pay for it. It runs with `securityLevel: "strict"`; the SVG it returns
// is sanitised again before it is inserted.

// Bundle size (npm run build, mermaid 12): the main chunk is about 500 kB
// (150 kB gzip) including markdown-it and DOMPurify. Mermaid itself is split
// into about 60 lazy chunks (core ~650 kB, one chunk per diagram type, ELK
// layout ~1.5 MB, ~5.9 MB of dist in all); none is fetched from the Tauri
// asset store until a comment containing a mermaid block is shown.

import DOMPurify from "dompurify";

export interface MermaidLike {
  initialize(config: Record<string, unknown>): void;
  parse(text: string): Promise<unknown>;
  render(id: string, text: string): Promise<{ svg: string }>;
}

export type MermaidLoader = () => Promise<MermaidLike>;

const bundled: MermaidLoader = async () => (await import("mermaid")).default as unknown as MermaidLike;

let initialised: MermaidLike | null = null;
let counter = 0;

export async function hydrateMermaid(root: ParentNode, load: MermaidLoader = bundled): Promise<void> {
  const blocks = Array.from(root.querySelectorAll<HTMLElement>('pre.mermaid-block[data-mermaid="pending"]'));
  if (blocks.length === 0) return;
  let mermaid: MermaidLike;
  try {
    mermaid = await load();
    if (initialised !== mermaid) {
      mermaid.initialize({ startOnLoad: false, securityLevel: "strict", theme: "default" });
      initialised = mermaid;
    }
  } catch (e) {
    for (const b of blocks) markError(b, e);
    return;
  }
  for (const block of blocks) {
    const source = block.textContent ?? "";
    const id = `kpdb-mermaid-${++counter}`;
    try {
      await mermaid.parse(source);
      const { svg } = await mermaid.render(id, source);
      const holder = document.createElement("div");
      holder.className = "mermaid-diagram";
      holder.innerHTML = DOMPurify.sanitize(svg, {
        USE_PROFILES: { svg: true, svgFilters: true, html: true },
        ADD_TAGS: ["foreignObject"],
      }) as unknown as string;
      block.replaceWith(holder);
    } catch (e) {
      // mermaid can leave its scratch element in <body> after a failure
      document.getElementById(id)?.remove();
      document.getElementById(`d${id}`)?.remove();
      markError(block, e);
    }
  }
}

function markError(block: HTMLElement, e: unknown): void {
  block.setAttribute("data-mermaid", "error");
  const note = document.createElement("div");
  note.className = "mermaid-error";
  note.textContent = `Diagram not rendered: ${e instanceof Error ? e.message.split("\n")[0] : String(e)}`;
  block.after(note);
}
