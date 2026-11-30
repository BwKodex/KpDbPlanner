import { describe, expect, it } from "vitest";
import { Controller, type Api } from "./controller";
import type { ChangeEvent } from "./generated/ChangeEvent";
import type { ObjectDetails } from "./generated/ObjectDetails";
import type { ProjectSummary } from "./generated/ProjectSummary";
import type { Scene } from "./generated/Scene";
import type { SceneUpdate } from "./generated/SceneUpdate";
import type { Status } from "./generated/Status";
import type { ThemeName } from "./generated/ThemeName";

const status: Status = { dirty: false, can_undo: false, can_redo: false, errors: 0, warnings: 0 };

function fakeApi() {
  const calls: string[] = [];
  let sceneNo = 0;
  const api: Api = {
    async openProject(path) {
      calls.push(`open ${path}`);
      return { path, name: "p", groups: [], objects: [], layout: null, layouts: [], status } as ProjectSummary;
    },
    async summary() {
      calls.push("summary");
      return { path: "/p", name: "p", groups: [], objects: [], layout: null, layouts: [], status };
    },
    async sceneUpdate(theme: ThemeName, have: number | null) {
      calls.push(`scene ${theme}`);
      sceneNo += 1;
      void have;
      const scene = { layout: `#${sceneNo}`, nodes: [], label_color: "#000000", hidden: [], links: [] } as Scene;
      return { kind: "full", serial: sceneNo, scene } as SceneUpdate;
    },
    async objectDetails(id) {
      calls.push(`details ${id}`);
      return { header: { id } } as unknown as ObjectDetails;
    },
  };
  return { api, calls };
}

const ev = (revision: number, changed_ids: string[], reset = false): ChangeEvent => ({
  revision,
  changed_ids,
  reset,
  status: { ...status, dirty: true },
});

describe("Controller", () => {
  it("opening loads the summary result and the scene for the theme, nothing else", async () => {
    const { api, calls } = fakeApi();
    const c = new Controller(api, "dark");
    await c.open("/p");
    expect(calls).toEqual(["open /p", "scene dark"]);
    expect(c.state.summary?.path).toBe("/p");
    expect(c.state.scene?.layout).toBe("#1");
  });

  it("a change event refetches the scene and takes the status from the event", async () => {
    const { api, calls } = fakeApi();
    const c = new Controller(api, "light");
    await c.open("/p");
    await c.handleChange(ev(1, ["t1"]));
    expect(calls.slice(2)).toEqual(["scene light"]);
    expect(c.state.status?.dirty).toBe(true);
    expect(c.state.scene?.layout).toBe("#2");
  });

  it("ignores events it has already seen or that are older", async () => {
    const { api, calls } = fakeApi();
    const c = new Controller(api, "light");
    await c.open("/p");
    await c.handleChange(ev(5, ["a"]));
    await c.handleChange(ev(5, ["a"]));
    await c.handleChange(ev(3, ["a"]));
    expect(calls.filter((x) => x.startsWith("scene"))).toHaveLength(2);
  });

  it("merges events that arrive while a scene is loading into one more fetch", async () => {
    const { api, calls } = fakeApi();
    const c = new Controller(api, "light");
    await c.open("/p");
    const all = [c.handleChange(ev(1, ["a"])), c.handleChange(ev(2, ["b"])), c.handleChange(ev(3, ["c"]))];
    await Promise.all(all);
    // the open, one fetch in flight and one shared follow-up: not one per event
    expect(calls.filter((x) => x.startsWith("scene"))).toHaveLength(3);
    expect(c.state.scene?.layout).toBe("#3");
  });

  it("reloads the details only when the shown Object changed (or on reset)", async () => {
    const { api, calls } = fakeApi();
    const c = new Controller(api, "light");
    await c.open("/p");
    await c.select("t1");
    expect(c.state.details?.header.id).toBe("t1");
    calls.length = 0;
    await c.handleChange(ev(1, ["other"]));
    expect(calls).toEqual(["scene light"]);
    calls.length = 0;
    await c.handleChange(ev(2, ["t1"]));
    expect(calls).toEqual(["scene light", "details t1"]);
    calls.length = 0;
    await c.handleChange(ev(3, [], true));
    expect(calls).toEqual(["summary", "scene light", "details t1"]);
  });

  it("changing the theme refetches only the scene", async () => {
    const { api, calls } = fakeApi();
    const c = new Controller(api, "light");
    await c.open("/p");
    calls.length = 0;
    await c.setTheme("dark");
    expect(calls).toEqual(["scene dark"]);
  });

  describe("delta scenes (ADR 0010)", () => {
    const node = (id: string, x: number) => ({ id, kind: "table", x }) as unknown as Scene["nodes"][number];
    const full = (serial: number, xs: number[]): SceneUpdate => ({
      kind: "full",
      serial,
      scene: {
        layout: "main",
        nodes: xs.map((x, i) => node(`n${i}`, x)),
        label_color: "#000000",
        hidden: [],
        links: [],
      },
    });
    function deltaApi(replies: SceneUpdate[]) {
      const asked: (number | null)[] = [];
      const api: Api = {
        ...fakeApi().api,
        async sceneUpdate(_theme, have) {
          asked.push(have);
          const r = replies.shift();
          if (!r) throw new Error("no reply scripted");
          return r;
        },
      };
      return { api, asked };
    }

    it("asks for a full scene on open, then for changes to the scene it holds", async () => {
      const { api, asked } = deltaApi([
        full(7, [0, 10, 20]),
        { kind: "delta", base: 7, serial: 8, nodes: [node("n1", 99)] },
      ]);
      const c = new Controller(api, "light");
      await c.open("/p");
      const first = c.state.scene!;
      await c.handleChange(ev(1, ["n1"]));
      expect(asked).toEqual([null, 7]);
      expect(c.state.scene!.nodes.map((n) => (n as unknown as { x: number }).x)).toEqual([0, 99, 20]);
      expect(c.state.scene!.nodes[0]).toBe(first.nodes[0]); // not copied
      expect(first.nodes[1]).not.toBe(c.state.scene!.nodes[1]);
    });

    it("starts over with a full scene after a reset event and after a theme change", async () => {
      const { api, asked } = deltaApi([full(1, [0]), full(2, [0]), { kind: "delta", base: 2, serial: 3, nodes: [] }, full(4, [0])]);
      const c = new Controller(api, "light");
      await c.open("/p");
      await c.handleChange(ev(1, [], true));
      await c.handleChange(ev(2, ["n0"]));
      await c.setTheme("dark");
      expect(asked).toEqual([null, null, 2, null]);
    });

    it("asks again for a full scene when a delta does not apply", async () => {
      const { api, asked } = deltaApi([
        full(1, [0]),
        { kind: "delta", base: 5, serial: 6, nodes: [] }, // for a scene this controller never had
        full(7, [1]),
      ]);
      const c = new Controller(api, "light");
      await c.open("/p");
      await c.handleChange(ev(1, ["n0"]));
      expect(asked).toEqual([null, 1, null]);
      expect((c.state.scene!.nodes[0] as unknown as { x: number }).x).toBe(1);
    });

    it("reports when the scene reflects an event", async () => {
      const { api } = deltaApi([full(1, [0]), { kind: "delta", base: 1, serial: 2, nodes: [] }]);
      const c = new Controller(api, "light");
      await c.open("/p");
      const done = c.whenSceneAt(4);
      const handled = c.handleChange(ev(4, ["n0"]));
      await done;
      await handled;
      await expect(c.whenSceneAt(4)).resolves.toBeUndefined();
    });
  });
});
