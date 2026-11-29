// Writes standalone HTML pages of canvas frames (several zoom levels, both
// themes) so a human or a headless browser can look at them. Skipped unless
// KPDB_SNAP_DIR is set; KPDB_SCENE is the light scene written by
//   cargo run --release -p kpdb-app --example scene_json -- <project> <scene.json>
// (the example also writes <scene>.dark.json and <scene>.fields.json).
// Not a regression test: it only produces files.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { describe, it } from "vitest";
import type { FieldRow } from "../generated/FieldRow";
import type { Scene } from "../generated/Scene";
import type { TableFields } from "../generated/TableFields";
import { sceneBounds } from "../render";
import { fitBounds } from "../viewport";
import { drawFrame } from "./draw";

const dir = process.env.KPDB_SNAP_DIR;
const scenePath = process.env.KPDB_SCENE;

describe.skipIf(!dir || !scenePath)("snapshot pages", () => {
  it("writes one page per theme and zoom", () => {
    const css = readFileSync(new URL("../style.css", import.meta.url), "utf8");
    const size = { w: 1000, h: 700 };
    mkdirSync(dir!, { recursive: true });
    const fieldRows: TableFields[] = JSON.parse(readFileSync(scenePath!.replace(".json", ".fields.json"), "utf8"));
    const fields = new Map<string, FieldRow[]>(fieldRows.map((t) => [t.id, t.fields]));
    for (const theme of ["light", "dark"] as const) {
      const file = theme === "light" ? scenePath! : scenePath!.replace(".json", ".dark.json");
      const scene: Scene = JSON.parse(readFileSync(file, "utf8"));
      const fit = fitBounds(sceneBounds(scene), size, 20);
      const tbl = scene.nodes.find((n) => n.id === "t0000")!;
      const at = (s: number) => ({
        scale: s,
        tx: size.w / 2 - (tbl.x + tbl.w / 2) * s,
        ty: size.h / 2 - (tbl.y + tbl.h / 2) * s,
      });
      const tile = scene.nodes.find((n) => n.collapsed);
      const views: [string, ReturnType<typeof at>][] = [
        ["1-fit", fit],
        ["2-boxes", at(Math.max(0.1, fit.scale * 2.4))],
        ["3-names", at(0.35)],
        ["4-fields", at(0.9)],
      ];
      if (tile) {
        const s = 1.6;
        views.push(["5-tile", { scale: s, tx: size.w / 2 - (tile.x + tile.w / 2) * s, ty: size.h / 2 - (tile.y + tile.h / 2) * s }]);
      }
      for (const [name, viewport] of views) {
        const f = drawFrame({ scene, viewport, size, selectedId: null, fields });
        const html = `<!doctype html><html lang="en" data-theme="${theme}"><head><meta charset="utf-8"><style>${css}
html,body{height:auto}body{display:block}#canvas{width:${size.w}px;height:${size.h}px;display:block;border:1px solid #888}</style></head><body><svg id="canvas" xmlns="http://www.w3.org/2000/svg"><g transform="translate(${viewport.tx} ${viewport.ty}) scale(${viewport.scale})">${f.html}</g></svg></body></html>`;
        writeFileSync(`${dir}/${theme}-${name}.html`, html);
      }
    }
  });
});
