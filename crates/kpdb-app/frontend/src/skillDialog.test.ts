// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { showSkillSaved } from "./skillDialog";

const saved = {
  skill_dir: "/repo/.agents/skills/kpdb-project",
  files: [{ path: "/repo/.agents/skills/kpdb-project/SKILL.md", outcome: "written" }],
  instruction_block: "## Database schema\n\nUse the skill.\n",
};

describe("the agent skill saved dialog", () => {
  it("shows the files and the instruction block, and Copy puts the block on the clipboard", async () => {
    const container = document.createElement("div");
    const copy = vi.fn(async () => {});
    showSkillSaved(container, saved, { copy });
    expect(container.hidden).toBe(false);
    expect(container.textContent).toContain("written: /repo/.agents/skills/kpdb-project/SKILL.md");
    expect(container.querySelector("pre")!.textContent).toBe(saved.instruction_block);
    (container.querySelector("#skill-copy") as HTMLButtonElement).click();
    await Promise.resolve();
    expect(copy).toHaveBeenCalledWith(saved.instruction_block);
  });

  it("Close hides it", () => {
    const container = document.createElement("div");
    showSkillSaved(container, saved, { copy: async () => {} });
    (container.querySelector("#skill-close") as HTMLButtonElement).click();
    expect(container.hidden).toBe(true);
  });
});
