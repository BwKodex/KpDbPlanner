// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { commentEditor } from "./commentEditor";

function type(el: HTMLTextAreaElement, text: string) {
  el.value = text;
  el.dispatchEvent(new Event("input", { bubbles: true }));
  el.dispatchEvent(new Event("change", { bubbles: true }));
}

function setup(value: string | null) {
  const commit = vi.fn();
  const root = commentEditor("comment", value, commit);
  document.body.replaceChildren(root);
  return { root, commit, area: root.querySelector("textarea")!, preview: root.querySelector(".md-preview")! };
}

describe("commentEditor", () => {
  it("previews the stored comment as Markdown", () => {
    const { preview } = setup("**bold** text");
    expect(preview.querySelector("strong")?.textContent).toBe("bold");
  });

  it("updates the preview as the author types, without committing", () => {
    const { area, preview, commit } = setup(null);
    area.value = "# Head";
    area.dispatchEvent(new Event("input", { bubbles: true }));
    expect(preview.querySelector("h1")?.textContent).toBe("Head");
    expect(commit).not.toHaveBeenCalled();
  });

  it("commits the typed text exactly, including a trailing newline and unicode", () => {
    const { area, commit } = setup("old");
    type(area, "Zażółć gęślą jaźń 🚀\n\nline\n");
    expect(commit).toHaveBeenCalledWith("Zażółć gęślą jaźń 🚀\n\nline\n");
  });

  it("keeps CRLF line endings of a stored comment when it is edited", () => {
    const { area, commit } = setup("one\r\ntwo\r\n");
    expect(area.value).toBe("one\ntwo\n"); // the textarea normalises; the stored text must not change by viewing
    type(area, "one\ntwo\nthree\n");
    expect(commit).toHaveBeenCalledWith("one\r\ntwo\r\nthree\r\n");
  });

  it("does not commit when the text is unchanged", () => {
    const { area, commit } = setup("one\r\ntwo\r\n");
    type(area, "one\ntwo\n");
    expect(commit).not.toHaveBeenCalled();
  });

  it("an emptied comment removes the key", () => {
    const { area, commit } = setup("x");
    type(area, "  \n");
    expect(commit).toHaveBeenCalledWith(null);
  });

  it("renders Mermaid blocks in the preview only when one is present", async () => {
    const { preview } = setup("```mermaid\ngraph TD\n  A-->B\n```");
    expect(preview.querySelector("pre.mermaid-block")).not.toBeNull();
  });
});
