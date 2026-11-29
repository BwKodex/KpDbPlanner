// Frame-cost measurement on the synthetic 5,000-Table Project. Skipped unless
// KPDB_SCENE points at a scene JSON written by
//   cargo run --release -p kpdb-app --example scene_json -- <project> <scene.json>
// Run: KPDB_SCENE=/tmp/scene.json npx vitest run src/canvas/perf
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import type { Scene } from "../generated/Scene";
import { sceneBounds } from "../render";
import { fitBounds } from "../viewport";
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
      rows.push(
        `${label.padEnd(5)} scale=${scale.toFixed(3)} level=${frame.level.padEnd(6)} drawn=${String(frame.drawn).padStart(5)} links=${String(frame.links).padStart(5)} html=${(frame.html.length / 1024).toFixed(0).padStart(6)} KB  build=${ms.toFixed(2)} ms`,
      );
    }
    console.log("\n" + rows.join("\n"));
    expect(worst).toBeLessThan(50);
  });
});
