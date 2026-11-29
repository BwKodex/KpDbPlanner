import { describe, expect, it } from "vitest";
import type { TerminalInfo } from "../generated/TerminalInfo";
import type { TerminalPreset } from "../generated/TerminalPreset";
import { TerminalTabs, type TerminalApi } from "./tabs";

function fakeApi() {
  const calls: string[] = [];
  let next = 1;
  const api: TerminalApi = {
    async open(rows, cols) {
      calls.push(`open ${rows}x${cols}`);
      return { id: next++, shell: "/bin/zsh", cwd: "/p" } as TerminalInfo;
    },
    async write(id, data) {
      calls.push(`write ${id} ${JSON.stringify(data)}`);
    },
    async resize(id, rows, cols) {
      calls.push(`resize ${id} ${rows}x${cols}`);
    },
    async close(id) {
      calls.push(`close ${id}`);
    },
    async presets() {
      return [];
    },
    async savePreset(p: TerminalPreset) {
      calls.push(`save ${p.name}`);
    },
    async deletePreset(name) {
      calls.push(`delete ${name}`);
    },
  };
  return { api, calls };
}

describe("TerminalTabs", () => {
  it("opens numbered tabs, activates the newest and closes the active one to a neighbour", async () => {
    const { api, calls } = fakeApi();
    const tabs = new TerminalTabs(api, () => {});
    const a = await tabs.newTab(24, 80);
    const b = await tabs.newTab(24, 80);
    expect(tabs.tabs.map((t) => t.title)).toEqual(["Terminal 1", "Terminal 2"]);
    expect(tabs.activeId).toBe(b.id);
    await tabs.close(b.id);
    expect(tabs.activeId).toBe(a.id);
    expect(calls).toContain(`close ${b.id}`);
    await tabs.close(a.id);
    expect(tabs.activeId).toBeNull();
  });

  it("buffers output that arrives before the view subscribes, then streams it", async () => {
    const { api } = fakeApi();
    const tabs = new TerminalTabs(api, () => {});
    const t = await tabs.newTab(24, 80);
    tabs.handleOutput({ id: t.id, data: "hel" });
    const got: string[] = [];
    tabs.subscribe(t.id, (d) => got.push(d));
    tabs.handleOutput({ id: t.id, data: "lo" });
    expect(got).toEqual(["hel", "lo"]);
    tabs.handleOutput({ id: 999, data: "ignored" }); // unknown tab: no throw
  });

  it("marks a tab exited when its shell ends", async () => {
    const { api } = fakeApi();
    let changes = 0;
    const tabs = new TerminalTabs(api, () => changes++);
    const t = await tabs.newTab(24, 80);
    tabs.handleExit({ id: t.id, code: 2 });
    expect(tabs.tabs[0]).toMatchObject({ exited: true, code: 2 });
    expect(changes).toBeGreaterThan(1);
  });

  it("runs a preset in a new tab named after it, typing the command and Enter", async () => {
    const { api, calls } = fakeApi();
    const tabs = new TerminalTabs(api, () => {});
    const t = await tabs.runPreset({ name: "Agent", command: "claude" }, 24, 80);
    expect(t.title).toBe("Agent");
    expect(calls).toContain(`write ${t.id} "claude\\r"`);
  });
});
