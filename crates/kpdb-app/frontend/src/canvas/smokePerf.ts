// `KPDB_SMOKE=perf target/release/kpdb-app <project>`: measures the canvas in
// the real webview (WebKit/WebView2), prints a table through the shell and
// exits. Not part of normal use. Numbers depend on the build profile: use a
// release build (`npm run tauri -- build --no-bundle`); a debug build's Rust
// side is 5-10x slower and says nothing about users.
import { invoke } from "@tauri-apps/api/core";
import { decodeScene } from "../sceneBin";
import type { Controller } from "../controller";
import type { ChangeEvent } from "../generated/ChangeEvent";
import type { ObjectDetails } from "../generated/ObjectDetails";
import type { ProjectSummary } from "../generated/ProjectSummary";
import type { Scene } from "../generated/Scene";
import type { TableFields } from "../generated/TableFields";
import { markTime } from "../perfMarks";
import { sceneBounds } from "../render";
import { fitBounds } from "../viewport";
import type { CanvasView } from "./view";

interface PerfApi {
  scene(theme: "light" | "dark"): Promise<Scene>;
  summary(): Promise<ProjectSummary>;
  objectDetails(id: string): Promise<ObjectDetails>;
  tableFields(ids: string[]): Promise<TableFields[]>;
  moveNode(id: string, x: number, y: number, drag: boolean): Promise<ChangeEvent>;
  endDrag(): Promise<void>;
  undo(): Promise<ChangeEvent>;
  smokeText(text: string): Promise<void>;
}

/**
 * Forces style and layout of what was just set (a hidden window gets no
 * animation frames, so painting cannot be awaited; layout is the part that
 * scales with the node count).
 */
const painted = async () => {
  const svg = document.getElementById("canvas") as unknown as SVGGraphicsElement;
  svg.getBoundingClientRect();
  (svg.firstElementChild as SVGGraphicsElement).getBBox();
};

const median = (xs: number[]) => [...xs].sort((a, b) => a - b)[Math.floor(xs.length / 2)];

/** Median wall time of `n` runs of an async step, in ms (WebKit rounds `performance.now()` to 1 ms). */
async function timed(n: number, f: (i: number) => Promise<unknown>): Promise<number> {
  const t: number[] = [];
  for (let i = 0; i < n; i++) {
    const a = performance.now();
    await f(i);
    t.push(performance.now() - a);
  }
  return median(t);
}

export async function runPerf(
  canvas: CanvasView,
  scene: Scene,
  api: PerfApi,
  controller: Pick<Controller, "whenSceneAt">,
  size: { w: number; h: number },
) {
  const lines: string[] = [`webview ${navigator.userAgent}`, `canvas ${size.w}x${size.h}`];
  const at = (name: string) => markTime(name);
  const t0 = at("open:start");
  if (t0 !== undefined) {
    const rel = (name: string) => {
      const t = at(name);
      return t === undefined ? "n/a" : (t - t0).toFixed(0);
    };
    lines.push(
      `open: summary (Group tree + 5k headers) after ${rel("open:summary")} ms, scene fetched after ${rel("open:scene")} ms, first draw after ${rel("open:drawn")} ms (from open request)`,
    );
  }
  const tables = scene.nodes.filter((n) => n.kind === "table");
  const mid = tables[Math.floor(tables.length / 2)];
  lines.push(
    `IPC (median): summary=${(await timed(9, () => api.summary())).toFixed(1)} ms, ` +
      `object_details=${(await timed(9, () => api.objectDetails(mid.id))).toFixed(1)} ms, ` +
      `table_fields(60)=${(await timed(9, () => api.tableFields(tables.slice(0, 60).map((n) => n.id)))).toFixed(1)} ms, ` +
      `scene (full)=${(await timed(9, () => api.scene("light"))).toFixed(1)} ms`,
  );
  // ADR 0010: the full scene as JSON (the default), as raw JSON bytes, and as the compact binary
  const json = await api.scene("light");
  const sameJson = JSON.stringify(decodeScene((await invoke<ArrayBuffer>("scene_bin", { theme: "light" })))) === JSON.stringify(json);
  const rawBytes = (await invoke<ArrayBuffer>("scene_raw", { theme: "light" })).byteLength;
  const binBytes = (await invoke<ArrayBuffer>("scene_bin", { theme: "light" })).byteLength;
  lines.push(
    `full scene fetch (median of 15): json=${(await timed(15, () => api.scene("light"))).toFixed(1)} ms (${(JSON.stringify(json).length / 1e6).toFixed(2)} MB), ` +
      `raw json bytes+parse=${(await timed(15, async () => JSON.parse(new TextDecoder().decode(await invoke<ArrayBuffer>("scene_raw", { theme: "light" }))))).toFixed(1)} ms (${(rawBytes / 1e6).toFixed(2)} MB), ` +
      `raw bytes only=${(await timed(15, () => invoke<ArrayBuffer>("scene_raw", { theme: "light" }))).toFixed(1)} ms, ` +
      `binary+decode=${(await timed(15, async () => decodeScene(await invoke<ArrayBuffer>("scene_bin", { theme: "light" })))).toFixed(1)} ms (${(binBytes / 1e6).toFixed(2)} MB), ` +
      `binary bytes only=${(await timed(15, () => invoke<ArrayBuffer>("scene_bin", { theme: "light" }))).toFixed(1)} ms; binary decodes identical to JSON: ${sameJson}`,
  );
  const fit = fitBounds(sceneBounds(scene), size, 40);
  const cases: [string, number | "fit"][] = [
    ["fit", "fit"],
    ["0.05", 0.05],
    ["0.1", 0.1],
    ["0.2", 0.2],
    ["0.3", 0.3],
    ["0.6", 0.6],
    ["1.0", 1],
    ["2.0", 2],
  ];
  const at1 = (s: number) => ({
    scale: s,
    tx: size.w / 2 - (mid.x + mid.w / 2) * s,
    ty: size.h / 2 - (mid.y + mid.h / 2) * s,
  });
  for (const [label, s] of cases) {
    const viewport = s === "fit" ? fit : at1(s);
    const js: number[] = [];
    const total: number[] = [];
    for (let i = 0; i < 9; i++) {
      canvas.setViewport(viewport);
      const t0 = performance.now();
      canvas.redraw(); // build markup + innerHTML
      js.push(performance.now() - t0);
      await painted();
      total.push(performance.now() - t0);
    }
    const f = canvas.lastFrame!;
    lines.push(
      `${label.padEnd(5)} level=${f.level.padEnd(6)} drawn=${String(f.drawn).padStart(5)} links=${String(f.links).padStart(5)}  redraw(js)=${median(js).toFixed(1)} ms  redraw+layout=${median(total).toFixed(1)} ms`,
    );
  }
  // pan: 200 mouse-move-sized steps; most are a transform only, a redraw
  // happens when the view leaves the drawn margin
  for (const s of [0.2, 1]) {
    canvas.setViewport(at1(s));
    canvas.redraw();
    const step: number[] = [];
    let redraws = 0;
    for (let i = 0; i < 200; i++) {
      const a = performance.now();
      canvas.panBy(-14, i % 40 < 20 ? -3 : 3);
      if (canvas.flushQueuedRedraw()) redraws++;
      await painted();
      step.push(performance.now() - a);
    }
    step.sort((a, b) => a - b);
    lines.push(
      `pan at ${s}: 200 steps, ${redraws} redraws; step median=${median(step).toFixed(1)} ms, p95=${step[190].toFixed(1)} ms, max=${step[199].toFixed(1)} ms`,
    );
  }
  // zoom: 60 wheel steps in and out around the middle of the canvas (every step redraws)
  {
    canvas.setViewport(at1(0.2));
    canvas.redraw();
    const step: number[] = [];
    for (let i = 0; i < 60; i++) {
      const a = performance.now();
      canvas.zoomBy({ x: size.w / 2, y: size.h / 2 }, i < 30 ? 1.12 : 1 / 1.12);
      canvas.flushQueuedRedraw();
      await painted();
      step.push(performance.now() - a);
    }
    step.sort((a, b) => a - b);
    lines.push(
      `zoom: 60 steps; step median=${median(step).toFixed(1)} ms, p95=${step[57].toFixed(1)} ms, max=${step[59].toFixed(1)} ms`,
    );
  }
  // IPC: what one drag step costs end to end, the way the app does it: the
  // core command, then the controller refreshes the scene from the change event
  const mv: number[] = [];
  const total: number[] = [];
  for (let i = 1; i <= 15; i++) {
    const a = performance.now();
    const ev = await api.moveNode(mid.id, mid.rel_x + 8 * i, mid.rel_y, true);
    mv.push(performance.now() - a);
    await controller.whenSceneAt(ev.revision); // the change event's own refresh, as in the app
    total.push(performance.now() - a);
  }
  await api.endDrag();
  await api.undo();
  lines.push(
    `drag step (Table): move_node IPC=${median(mv).toFixed(1)} ms, until the scene shown is updated=${median(total).toFixed(1)} ms (median of 15; ${(1000 / median(total)).toFixed(0)} steps/s)`,
  );
  // a Group-header drag, which has no local preview: the same steps on a Group
  const group = scene.nodes.find((n) => n.kind === "group" && n.collapsed === false && (n.table_count ?? 0) > 20);
  if (group) {
    const gt: number[] = [];
    for (let i = 1; i <= 9; i++) {
      const a = performance.now();
      const ev = await api.moveNode(group.id, group.rel_x + 8 * i, group.rel_y, true);
      await controller.whenSceneAt(ev.revision);
      gt.push(performance.now() - a);
    }
    await api.endDrag();
    await api.undo();
    lines.push(`drag step (Group ${group.id}, ${group.table_count} Tables): ${median(gt).toFixed(1)} ms with scene refresh (median of 9)`);
  }
  await api.smokeText(lines.join("\n"));
}
