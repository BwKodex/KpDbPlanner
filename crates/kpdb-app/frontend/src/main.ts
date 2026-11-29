import { open as pickFolder } from "@tauri-apps/plugin-dialog";
import { api, terminalApi } from "./api";
import { initTerminalPanel } from "./terminal/panel";
import { Controller } from "./controller";
import type { CommandError } from "./generated/CommandError";
import { Editing } from "./editing";
import "./external/external.css";
import { externalApi } from "./external/api";
import { ExternalPanel } from "./external/panel";
import { renderScene, sceneBounds } from "./render";
import {
  effectiveTheme,
  loadPreference,
  nextPreference,
  savePreference,
  type ThemePreference,
} from "./theme";
import { fitBounds, initialViewport, panBy, zoomAt, type Viewport } from "./viewport";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

const store = (() => {
  try {
    return window.localStorage;
  } catch {
    return undefined;
  }
})();
const darkQuery = window.matchMedia("(prefers-color-scheme: dark)");
let preference: ThemePreference = loadPreference(store);

const controller = new Controller(api, effectiveTheme(preference, darkQuery.matches));
let viewport: Viewport = initialViewport();
let selected: string | null = null;
let fitOnNextScene = false;
let changedExternally = new Set<string>();

const editing = new Editing({
  api,
  getState: () => controller.state,
  report: (text, isError = false) => say(text, isError),
  selectOnCanvas: (id) => {
    const kind = controller.state.scene?.nodes.find((n) => n.id === id)?.kind;
    selected = kind && kind !== "group" ? id : null;
    drawScene();
  },
  reveal: (id) => reveal(id),
});

// External changes, degraded mode and recovery (#32): its own module.
const external: ExternalPanel = new ExternalPanel({
  api: externalApi,
  root: $("external-panel"),
  navigate: (id) => void editing.navigate(id),
  highlight: (ids) => {
    changedExternally = ids;
    drawScene();
  },
  report: (text, isError = false) => say(text, isError),
  onRemoved: (ids) => {
    if (selected !== null && ids.includes(selected)) void selectNode(null);
  },
});
externalApi.onFilesChanged((c) => external.handleDiskChange(c));
externalApi.onWatchDegraded((d) => external.handleDegraded(d.reason));
window.addEventListener("focus", () => void external.handleFocus());

// ---- canvas -------------------------------------------------------------

const wrap = $("canvas-wrap");
const SVG_NS = "http://www.w3.org/2000/svg";
const svg = document.createElementNS(SVG_NS, "svg");
svg.id = "canvas";
const world = document.createElementNS(SVG_NS, "g");
svg.appendChild(world);
wrap.appendChild(svg);
const empty = document.createElement("div");
empty.id = "empty";
empty.textContent = "Open a Project folder to see it here.";
wrap.appendChild(empty);

function applyViewport() {
  world.setAttribute("transform", `translate(${viewport.tx} ${viewport.ty}) scale(${viewport.scale})`);
}

function drawScene() {
  const scene = controller.state.scene;
  empty.hidden = !!controller.state.summary;
  world.innerHTML = scene ? renderScene(scene, selected, viewport.scale, changedExternally) : "";
  if (scene && fitOnNextScene) {
    fitOnNextScene = false;
    const r = svg.getBoundingClientRect();
    viewport = fitBounds(sceneBounds(scene), { w: r.width, h: r.height }, 40);
    world.innerHTML = renderScene(scene, selected, viewport.scale, changedExternally);
  }
  applyViewport();
  if (scene && scene.nodes.length > 0) {
    // no-op unless the app runs under KPDB_SMOKE (see shell.rs)
    api.smokeReport(world.querySelectorAll(".node").length, document.documentElement.dataset.theme ?? "");
  }
}

let redrawTimer: number | undefined;
function redrawSoon() {
  window.clearTimeout(redrawTimer);
  redrawTimer = window.setTimeout(drawScene, 120); // title sizes depend on the zoom
}

svg.addEventListener(
  "wheel",
  (e) => {
    e.preventDefault();
    const r = svg.getBoundingClientRect();
    const at = { x: e.clientX - r.left, y: e.clientY - r.top };
    if (e.ctrlKey || e.metaKey) {
      viewport = zoomAt(viewport, at, Math.exp(-e.deltaY * 0.01));
    } else if (e.shiftKey || e.altKey) {
      viewport = zoomAt(viewport, at, Math.exp(-e.deltaY * 0.0015));
    } else {
      // trackpad two-finger scroll pans; a plain wheel zooms (see below)
      viewport = e.deltaMode === 0 && Math.abs(e.deltaX) + Math.abs(e.deltaY) < 50 && !Number.isInteger(e.deltaY)
        ? panBy(viewport, -e.deltaX, -e.deltaY)
        : zoomAt(viewport, at, Math.exp(-e.deltaY * 0.0015));
    }
    applyViewport();
    redrawSoon();
  },
  { passive: false },
);

let drag: { x: number; y: number; moved: boolean } | null = null;
svg.addEventListener("pointerdown", (e) => {
  if (e.button !== 0) return;
  drag = { x: e.clientX, y: e.clientY, moved: false };
  svg.setPointerCapture(e.pointerId);
  svg.classList.add("panning");
});
svg.addEventListener("pointermove", (e) => {
  if (!drag) return;
  const dx = e.clientX - drag.x;
  const dy = e.clientY - drag.y;
  if (Math.abs(dx) + Math.abs(dy) > 3) drag.moved = true;
  drag.x = e.clientX;
  drag.y = e.clientY;
  viewport = panBy(viewport, dx, dy);
  applyViewport();
});
svg.addEventListener("pointerup", (e) => {
  const wasClick = drag !== null && !drag.moved;
  drag = null;
  svg.classList.remove("panning");
  if (wasClick) {
    const id = (e.target as Element).closest("[data-id]")?.getAttribute("data-id") ?? null;
    selectNode(id);
  }
});
svg.addEventListener("dblclick", (e) => {
  const g = (e.target as Element).closest("[data-id]");
  if (!g || g.getAttribute("data-kind") !== "group") return;
  const id = g.getAttribute("data-id")!;
  const collapsed = controller.state.scene?.nodes.find((n) => n.id === id)?.collapsed ?? false;
  run(api.setCollapsed(id, !collapsed));
});

async function selectNode(id: string | null) {
  // Groups are inspected but not drawn as selected; Objects are both.
  const kind = controller.state.scene?.nodes.find((n) => n.id === id)?.kind;
  selected = kind && kind !== "group" ? id : null;
  drawScene();
  await run(editing.inspect(id));
}

/** Centre the canvas on a node (used when the problems panel navigates). */
function reveal(id: string) {
  const n = controller.state.scene?.nodes.find((x) => x.id === id);
  if (!n) return;
  const r = svg.getBoundingClientRect();
  viewport = {
    ...viewport,
    tx: r.width / 2 - (n.x + n.w / 2) * viewport.scale,
    ty: r.height / 2 - (n.y + n.h / 2) * viewport.scale,
  };
  drawScene();
}

// ---- toolbar, status, theme --------------------------------------------

function drawStatus() {
  const { summary, status } = controller.state;
  $("title").textContent = summary ? `${summary.name}${status?.dirty ? " •" : ""}` : "";
}

function say(text: string, isError = false) {
  const m = $("message");
  m.textContent = text;
  m.classList.toggle("error", isError);
}

/** Await a command; show a refusal's diagnostics instead of throwing. */
async function run(p: Promise<unknown>) {
  try {
    await p;
    say("");
  } catch (e) {
    const err = e as CommandError;
    say(err.diagnostics ? err.diagnostics.map((d) => `${d.code}: ${d.message}`).join("; ") : String(e), true);
  }
}

function applyTheme() {
  const theme = effectiveTheme(preference, darkQuery.matches);
  document.documentElement.dataset.theme = theme;
  $("theme").textContent = `Theme: ${preference}`;
  return theme;
}

$("theme").addEventListener("click", () => {
  preference = nextPreference(preference);
  savePreference(store, preference);
  run(controller.setTheme(applyTheme()));
});
darkQuery.addEventListener("change", () => run(controller.setTheme(applyTheme())));

async function openPath(path: string) {
  fitOnNextScene = true;
  selected = null;
  changedExternally = new Set();
  external.reset();
  try {
    await Promise.all([controller.open(path), editing.inspect(null)]);
    say("");
    void external.offerRecovery();
  } catch (e) {
    // a Project that cannot be read into a model: list why instead of a canvas
    const err = e as CommandError;
    if (err.diagnostics) external.showOpenFailure(err);
    say(err.diagnostics ? err.diagnostics.map((d) => `${d.code}: ${d.message}`).join("; ") : String(e), true);
  }
}
$("open").addEventListener("click", async () => {
  const dir = await pickFolder({ directory: true, title: "Open a KpDbPlanner Project folder" });
  if (typeof dir === "string") await openPath(dir);
});
$("fit").addEventListener("click", () => {
  const scene = controller.state.scene;
  const r = svg.getBoundingClientRect();
  viewport = scene ? fitBounds(sceneBounds(scene), { w: r.width, h: r.height }, 40) : initialViewport();
  drawScene();
});
controller.subscribe(() => {
  drawScene();
  drawStatus();
  editing.refresh();
  external.setStatus(controller.state.status);
});

// Terminal panel (#52): its own module; main only wires it in.
const terminalPanel = initTerminalPanel({
  container: $("terminal-panel"),
  api: terminalApi,
  isProjectOpen: () => !!controller.state.summary,
  say,
});
$("terminal-toggle").addEventListener("click", () => terminalPanel.toggle());
window.addEventListener("keydown", (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key === "`") terminalPanel.toggle();
});
// Files changed by another program (a coding agent in the terminal): the
// reload arrives as a `project-changed` event; `files-changed` is handled by
// the external-changes panel above.
// The event stream is the only way the frontend learns of changes.
api.onChange((ev) => run(Promise.all([controller.handleChange(ev), editing.handleChange(ev)])));
applyTheme();
run(editing.loadSettings());
api.startupPath().then((p) => (p ? openPath(p) : undefined));
