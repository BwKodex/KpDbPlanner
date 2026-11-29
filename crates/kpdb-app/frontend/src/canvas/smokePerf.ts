// `KPDB_SMOKE=perf target/release/kpdb-app <project>`: measures the canvas in
// the real webview (WebKit/WebView2), prints a table through the shell and
// exits. Not part of normal use. Numbers depend on the build profile: use a
// release build (`npm run tauri -- build --no-bundle`); a debug build's Rust
// side is 5-10x slower and says nothing about users.
import type { Controller } from "../controller";
import type { ChangeEvent } from "../generated/ChangeEvent";
import type { ObjectDetails } from "../generated/ObjectDetails";
import type { ProjectSummary } from "../generated/ProjectSummary";
import type { Scene } from "../generated/Scene";
import type { SceneUpdate } from "../generated/SceneUpdate";
import type { TableFields } from "../generated/TableFields";
import { markTime } from "../perfMarks";
import { sceneBounds } from "../render";
import { fitBounds } from "../viewport";
import type { CanvasView } from "./view";

interface PerfApi {
  scene(theme: "light" | "dark"): Promise<Scene>;
  sceneUpdate(theme: "light" | "dark", have: number | null): Promise<SceneUpdate>;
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
    const slow: string[] = [];
    for (let i = 0; i < 60; i++) {
      const a = performance.now();
      canvas.zoomBy({ x: size.w / 2, y: size.h / 2 }, i < 30 ? 1.12 : 1 / 1.12);
      canvas.flushQueuedRedraw();
      const js = performance.now() - a;
      await painted();
      const took = performance.now() - a;
      step.push(took);
      if (took >= 15) {
        const f = canvas.lastFrame!;
        slow.push(`step ${i} scale ${canvas.viewport.scale.toFixed(2)} ${f.level} drawn=${f.drawn} js=${js.toFixed(0)} total=${took.toFixed(0)}`);
      }
    }
    step.sort((a, b) => a - b);
    if (slow.length) lines.push(`zoom steps over 15 ms: ${slow.join("; ")}`);
    lines.push(
      `zoom: 60 steps; step median=${median(step).toFixed(1)} ms, p95=${step[57].toFixed(1)} ms, max=${step[59].toFixed(1)} ms`,
    );
  }
  lines.push(
    `IPC (median): summary=${(await timed(9, () => api.summary())).toFixed(1)} ms, ` +
      `object_details=${(await timed(9, () => api.objectDetails(mid.id))).toFixed(1)} ms, ` +
      `table_fields(60)=${(await timed(9, () => api.tableFields(tables.slice(0, 60).map((n) => n.id)))).toFixed(1)} ms, ` +
      `scene (full)=${(await timed(9, () => api.scene("light"))).toFixed(1)} ms`,
  );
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
  // the same scene as a full reply and as an empty delta: the difference is the cost of
  // building, serialising, shipping and parsing 5,450 nodes that the delta saves (the core
  // builds the scene either way). Last, because it changes what the core thinks was sent.
  {
    let serial: number | null = null;
    const first = await api.sceneUpdate("light", null);
    serial = first.serial;
    const fullMs = await timed(9, () => api.sceneUpdate("light", null));
    const first2 = await api.sceneUpdate("light", null);
    serial = first2.serial;
    const deltaMs = await timed(9, async () => {
      const u = await api.sceneUpdate("light", serial);
      serial = u.serial;
      if (u.kind !== "delta") throw new Error("expected a delta");
    });
    lines.push(`scene_update (median of 9): full=${fullMs.toFixed(1)} ms, delta (nothing changed)=${deltaMs.toFixed(1)} ms`);
  }
  await api.smokeText(lines.join("\n"));
}
