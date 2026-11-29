import { describe, expect, it } from "vitest";
import fixture from "./fixtures/sceneUpdates.json";
import type { Scene } from "./generated/Scene";
import type { SceneNode } from "./generated/SceneNode";
import type { SceneUpdate } from "./generated/SceneUpdate";
import { applyUpdate } from "./sceneDelta";

interface Step {
  name: string;
  held: Scene | null;
  heldSerial: number | null;
  update: SceneUpdate;
  expected: Scene;
}

describe("applyUpdate", () => {
  // These updates were produced by the Rust core (tests/scene_delta.rs), and
  // `expected` is what its `SceneUpdate::apply_to` made of them.
  for (const step of (fixture as unknown as { steps: Step[] }).steps) {
    it(`agrees with the core: ${step.name}`, () => {
      const held = step.held && step.heldSerial !== null ? { scene: step.held, serial: step.heldSerial } : null;
      const before = JSON.stringify(held);
      const out = applyUpdate(held, step.update);
      expect(out?.scene).toEqual(step.expected);
      expect(out?.serial).toBe(step.update.serial);
      expect(JSON.stringify(held)).toBe(before); // never mutates what it was given
    });
  }

  const node = (id: string, x: number): SceneNode =>
    ({ id, kind: "table", parent: null, label: id, x, y: 0, w: 10, h: 10, preview: [] }) as unknown as SceneNode;
  const scene = (): Scene => ({
    layout: "main",
    nodes: [node("a", 0), node("b", 5)],
    label_color: "#000000",
    hidden: [],
    links: [],
  });

  it("replaces changed nodes by Id and keeps their order", () => {
    const held = { scene: scene(), serial: 3 };
    const out = applyUpdate(held, { kind: "delta", base: 3, serial: 4, nodes: [node("b", 99)] });
    expect(out?.scene.nodes.map((n) => [n.id, n.x])).toEqual([
      ["a", 0],
      ["b", 99],
    ]);
    expect(out?.scene.nodes[0]).toBe(held.scene.nodes[0]); // unchanged nodes are shared, not copied
    expect(held.scene.nodes[1].x).toBe(5);
  });

  it("refuses a delta for another scene, for nothing, or naming an unknown node", () => {
    const held = { scene: scene(), serial: 3 };
    expect(applyUpdate(held, { kind: "delta", base: 2, serial: 4, nodes: [] })).toBeNull();
    expect(applyUpdate(null, { kind: "delta", base: 3, serial: 4, nodes: [] })).toBeNull();
    expect(applyUpdate(held, { kind: "delta", base: 3, serial: 4, nodes: [node("zzz", 1)] })).toBeNull();
  });

  it("a full scene replaces whatever is held", () => {
    const next = { ...scene(), layout: "other" };
    expect(applyUpdate({ scene: scene(), serial: 1 }, { kind: "full", serial: 9, scene: next })).toEqual({
      scene: next,
      serial: 9,
    });
  });

  it("chains: each delta applies to the result of the last", () => {
    let held: { scene: Scene; serial: number } | null = { scene: scene(), serial: 1 };
    for (let i = 2; i < 50; i++) {
      held = applyUpdate(held, { kind: "delta", base: i - 1, serial: i, nodes: [node("a", i)] });
      expect(held?.scene.nodes[0].x).toBe(i);
    }
  });
});
