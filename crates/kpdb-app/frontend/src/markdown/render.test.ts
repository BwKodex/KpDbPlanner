// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { renderMarkdown } from "./render";

function dom(src: string): HTMLElement {
  const d = document.createElement("div");
  d.innerHTML = renderMarkdown(src);
  return d;
}

describe("renderMarkdown", () => {
  it("renders CommonMark", () => {
    const d = dom("# Title\n\nsome *emphasis* and `code`\n\n- a\n- b\n");
    expect(d.querySelector("h1")?.textContent).toBe("Title");
    expect(d.querySelector("em")?.textContent).toBe("emphasis");
    expect(d.querySelectorAll("li")).toHaveLength(2);
  });
});

const HOSTILE: [string, string][] = [
  ["script tag", "<script>alert(1)</script>"],
  ["inline handler", '<img src=x onerror="alert(1)">'],
  ["handler in div", '<div onclick="alert(1)">hi</div>'],
  ["javascript link", "[x](javascript:alert(1))"],
  ["obfuscated javascript link", "[x](jav&#x09;ascript:alert(1))"],
  ["mixed case javascript link", "[x](JaVaScRiPt:alert(1))"],
  ["data html link", "[x](data:text/html;base64,PHNjcmlwdD5hbGVydCgxKTwvc2NyaXB0Pg==)"],
  ["autolink javascript", "<javascript:alert(1)>"],
  ["svg payload", "<svg onload=alert(1)><circle/></svg>"],
  ["svg script", "<svg><script>alert(1)</script></svg>"],
  ["math payload", "<math><mtext><table><mglyph><style><img src=x onerror=alert(1)>"],
  ["mxss noscript", '<noscript><p title="</noscript><img src=x onerror=alert(1)>">'],
  ["nested obfuscated", "<scr<script>ipt>alert(1)</scr</script>ipt>"],
  ["iframe", '<iframe src="https://evil.example"></iframe>'],
  ["style", "<style>body{background:url(https://evil.example/x)}</style>"],
  ["form", '<form action="https://evil.example"><input name=a></form>'],
  ["meta refresh", '<meta http-equiv="refresh" content="0;url=https://evil.example">'],
  ["markdown image remote", "![x](https://evil.example/track.png)"],
  ["image onerror via title", '![x](a "\\" onerror=\\"alert(1)")'],
  ["html block", "<details open ontoggle=alert(1)><summary>x</summary></details>"],
  ["entity script", "&lt;script&gt;alert(1)&lt;/script&gt;"],
];

describe("renderMarkdown hostile input", () => {
  it.each(HOSTILE)("neutralises %s", (_name, src) => {
    const d = dom(src);
    expect(d.querySelector("script,iframe,style,form,meta,svg,math,object,embed,noscript,img,link")).toBeNull();
    for (const el of d.querySelectorAll("*")) {
      for (const a of Array.from(el.attributes)) {
        expect(a.name.startsWith("on"), `${a.name} on <${el.tagName}>`).toBe(false);
        if (a.name === "href" || a.name === "src") expect(a.value).toMatch(/^(https?|mailto):/i);
      }
    }
    for (const el of d.querySelectorAll("*")) {
      for (const a of Array.from(el.attributes)) expect(a.value).not.toMatch(/javascript:/i);
    }
  });

  it("shows an image as its alt text and never fetches it", () => {
    expect(dom("![a diagram](https://evil.example/t.png)").textContent).toContain("a diagram");
  });

  it("shows raw HTML as inert text instead of dropping the author's words", () => {
    expect(dom("a <b>bold</b> b").textContent).toContain("<b>bold</b>");
  });
});

describe("mathematics", () => {
  const html = (s: string) => renderMarkdown(s);
  it("renders inline $...$ with KaTeX", () => {
    const out = html("Energy $E = mc^2$ here");
    expect(out).toContain('class="katex"');
    expect(out).toContain("<math");
    expect(out).toContain("E = mc^2"); // the MathML annotation keeps the source
  });
  it("renders $$...$$ as a display block, on one line or several", () => {
    expect(html("$$x^2$$")).toContain("katex-display");
    expect(html("$$\n\\int_0^1 x\\,dx\n$$")).toContain("katex-display");
  });
  it("leaves prices and unclosed delimiters alone", () => {
    expect(html("costs $5 and $6")).not.toContain("katex");
    expect(html("only one $ here")).not.toContain("katex");
    expect(html("$$ never closed")).not.toContain("katex");
  });
  it("keeps an unclosed $$ from interrupting a paragraph", () => {
    const out = html("some text\n$$ never closed\nmore text");
    expect(out).not.toContain("katex");
    expect(out.match(/<p>/g)).toHaveLength(1);
    expect(out).toContain("more text");
  });
  it("does not treat text after a closing $$ as part of a block formula", () => {
    const out = html("$$x$$ and more\n\nnext paragraph\n\n$$y$$");
    expect(out).toContain("and more");
    expect(out).toContain("next paragraph");
    expect(out.match(/katex-display/g)).toHaveLength(1);
  });
  it("shows an invalid formula as an error, not an exception", () => {
    expect(() => html("$\\badmacro{$")).not.toThrow();
  });
  it("does not let a formula smuggle in script or event handlers", () => {
    const out = html("$\\href{javascript:alert(1)}{x}$ $\\htmlClass{a}{x}$");
    const d = document.createElement("div");
    d.innerHTML = out;
    expect(d.querySelector("a, [href], script, [onerror], [onclick]")).toBeNull();
  });
});
