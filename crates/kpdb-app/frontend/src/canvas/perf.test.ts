// Frame-cost measurement on the synthetic 5,000-Table Project. Skipped unless
// KPDB_SCENE points at a scene JSON written by
//   cargo run --release -p kpdb-app --example scene_json -- <project> <scene.json>
// Run: KPDB_SCENE=/tmp/scene.json npx vitest run src/canvas/perf
// CI runs it on Linux (see .github/workflows/ci.yml). The budgets below are
// generous on purpose: locally every frame builds in 0.1-0.5 ms and a delta
// applies in about 0.2 ms, so a 20 ms (frame) and 10 ms (delta) gate is 40x
// the measurement and only fails when something goes from "draws what is on
// screen" to "draws or copies everything" (a 5,450-node frame costs 10+ ms).
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import type { Scene } from "../generated/Scene";
import { sceneBounds } from "../render";
import { fitBounds } from "../viewport";
import type { SceneUpdate } from "../generated/SceneUpdate";
import { applyUpdate } from "../sceneDelta";
import { drawFrame } from "./draw";

const path = process.env.KPDB_SCENE;
const size = { w: 1400, h: 900 };

function median(f: () => void, n = 15): number {
  const t: number[] = [];
  for (let i = 0; i < n; i++) {
    const a = performance.now();
    f();
    t.push(performance.now() - a);
  }
  return t.sort((a, b) => a - b)[Math.floor(n / 2)];
}

describe.skipIf(!path)("frame cost at 5,000 Tables", () => {
  const scene: Scene = path ? JSON.parse(readFileSync(path, "utf8")) : ({} as Scene);
  const fields = new Map();

  it("stays small at every zoom level, because only what is on screen is drawn", () => {
    const fit = fitBounds(sceneBounds(scene), size, 40);
    // a Table in the middle of the Project to zoom into
    const mid = scene.nodes.filter((n) => n.kind === "table")[2500];
    const rows: string[] = [];
    let worst = 0;
    let maxDrawn = 0;
    for (const [label, scale] of [
      ["fit", fit.scale],
      ["0.05", 0.05],
      ["0.1", 0.1],
      ["0.2", 0.2],
      ["0.3", 0.3],
      ["0.6", 0.6],
      ["1.0", 1],
      ["2.0", 2],
    ] as const) {
      const viewport =
        label === "fit"
          ? fit
          : { scale, tx: size.w / 2 - (mid.x + mid.w / 2) * scale, ty: size.h / 2 - (mid.y + mid.h / 2) * scale };
      let frame = drawFrame({ scene, viewport, size, selectedId: null, fields, margin: 300 });
      const ms = median(() => {
        frame = drawFrame({ scene, viewport, size, selectedId: null, fields, margin: 300 });
      });
      worst = Math.max(worst, ms);
      maxDrawn = Math.max(maxDrawn, frame.drawn);
      rows.push(
        `${label.padEnd(5)} scale=${scale.toFixed(3)} level=${frame.level.padEnd(6)} drawn=${String(frame.drawn).padStart(5)} links=${String(frame.links).padStart(5)} html=${(frame.html.length / 1024).toFixed(0).padStart(6)} KB  build=${ms.toFixed(2)} ms`,
      );
    }
    console.log("\n" + rows.join("\n"));
    expect(worst).toBeLessThan(20);
    expect(maxDrawn, "culling keeps most of the Project off the frame").toBeLessThan(scene.nodes.length / 2);
  });

  it("applies a delta scene to the cache in a fraction of a frame", () => {
    const first = scene.nodes.find((n) => n.kind === "table")!;
    let held = { scene, serial: 1 };
    const t: number[] = [];
    for (let i = 0; i < 30; i++) {
      const update: SceneUpdate = {
        kind: "delta",
        base: held.serial,
        serial: held.serial + 1,
        nodes: [{ ...first, x: first.x + i, rel_x: first.rel_x + i }],
      };
      const a = performance.now();
      const next = applyUpdate(held, update);
      t.push(performance.now() - a);
      expect(next).not.toBeNull();
      held = next!;
    }
    t.sort((a, b) => a - b);
    console.log(`applyUpdate (1 node of ${scene.nodes.length}): median ${t[15].toFixed(2)} ms, worst ${t[29].toFixed(2)} ms`);
    expect(t[29]).toBeLessThan(10);
  });
});
