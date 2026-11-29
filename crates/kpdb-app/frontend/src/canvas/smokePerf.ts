// `KPDB_SMOKE=perf target/debug/kpdb-app <project>`: measures the canvas in
// the real webview (WebKit/WebView2), prints a table through the shell and
// exits. Not part of normal use.
import type { ChangeEvent } from "../generated/ChangeEvent";
import type { Scene } from "../generated/Scene";
import { sceneBounds } from "../render";
import { fitBounds } from "../viewport";
import type { CanvasView } from "./view";

interface PerfApi {
  scene(theme: "light" | "dark"): Promise<Scene>;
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

export async function runPerf(canvas: CanvasView, scene: Scene, api: PerfApi, size: { w: number; h: number }) {
  const lines: string[] = [`webview ${navigator.userAgent}`, `canvas ${size.w}x${size.h}`];
  const mid = scene.nodes.filter((n) => n.kind === "table")[Math.floor(scene.nodes.length / 2)];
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
  for (const [label, s] of cases) {
    const viewport =
      s === "fit"
        ? fit
        : { scale: s, tx: size.w / 2 - (mid.x + mid.w / 2) * s, ty: size.h / 2 - (mid.y + mid.h / 2) * s };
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
    js.sort((a, b) => a - b);
    total.sort((a, b) => a - b);
    const f = canvas.lastFrame!;
    lines.push(
      `${label.padEnd(5)} level=${f.level.padEnd(6)} drawn=${String(f.drawn).padStart(5)} links=${String(f.links).padStart(5)}  redraw(js)=${js[4].toFixed(1)} ms  redraw+layout=${total[4].toFixed(1)} ms`,
    );
  }
  // pan: transform-only frames within the drawn margin
  // IPC: what one drag step costs end to end (core command + scene fetch)
  const mv: number[] = [];
  const sc: number[] = [];
  for (let i = 1; i <= 10; i++) {
    let t = performance.now();
    await api.moveNode(mid.id, mid.rel_x + 8 * i, mid.rel_y, true);
    mv.push(performance.now() - t);
    t = performance.now();
    await api.scene("light");
    sc.push(performance.now() - t);
  }
  await api.endDrag();
  await api.undo();
  mv.sort((a, b) => a - b);
  sc.sort((a, b) => a - b);
  lines.push(
    `drag step: move_node IPC=${mv[5].toFixed(1)} ms, scene IPC+parse=${sc[5].toFixed(1)} ms (median of 10)`,
  );
  await api.smokeText(lines.join("\n"));
}
