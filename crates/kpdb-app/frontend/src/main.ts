import { open as pickFolder } from "@tauri-apps/plugin-dialog";
import { api } from "./api";
import { Controller } from "./controller";
import type { CommandError } from "./generated/CommandError";
import { runPerf } from "./canvas/smokePerf";
import { CanvasView } from "./canvas/view";
import {
  effectiveTheme,
  loadPreference,
  nextPreference,
  savePreference,
  type ThemePreference,
} from "./theme";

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
let selected: string | null = null;
let fitOnNextScene = false;

// ---- canvas -------------------------------------------------------------

const wrap = $("canvas-wrap");
const empty = document.createElement("div");
empty.id = "empty";
empty.textContent = "Open a Project folder to see it here.";
wrap.appendChild(empty);

const canvas = new CanvasView(wrap, {
  scene: () => controller.state.scene,
  api,
  onSelect: (id) => selectNode(id),
  run: (p) => run(p),
});
window.addEventListener("resize", () => canvas.redraw());

let perfStarted = false;
function drawScene() {
  const scene = controller.state.scene;
  empty.hidden = !!controller.state.summary;
  if (scene && fitOnNextScene) {
    fitOnNextScene = false;
    canvas.fit();
  } else canvas.sceneChanged();
  if (scene && scene.nodes.length > 0 && !perfStarted) {
    perfStarted = true;
    api.smokeMode().then((m) => {
      if (m === "perf") void runPerf(canvas, scene, api, { w: wrap.clientWidth, h: wrap.clientHeight });
    });
  }
  if (scene && scene.nodes.length > 0) {
    // no-op unless the app runs under KPDB_SMOKE (see shell.rs)
    api.smokeReport(wrap.querySelectorAll(".node").length, document.documentElement.dataset.theme ?? "");
  }
}

async function selectNode(id: string | null) {
  const kind = controller.state.scene?.nodes.find((n) => n.id === id)?.kind;
  selected = kind && kind !== "group" ? id : null;
  await run(controller.select(selected));
}

// ---- details panel ------------------------------------------------------

const details = $("details");
function drawDetails() {
  const d = controller.state.details;
  details.hidden = !d || selected === null;
  if (!d) return;
  const rows = d.fields
    .map(
      (f) =>
        `<tr><td>${f.primary_key ? "🔑 " : ""}${escapeHtml(f.id)}</td><td class="muted">${escapeHtml(f.type_label)}${f.nullable ? "?" : ""}</td></tr>`,
    )
    .join("");
  details.innerHTML = `<h2>${escapeHtml(d.header.display_name)}</h2><div class="muted">${escapeHtml(d.header.kind)} · ${escapeHtml(d.header.db_name)}</div>${d.comment ? `<p>${escapeHtml(d.comment)}</p>` : ""}${rows ? `<table>${rows}</table>` : ""}`;
}
function escapeHtml(s: string) {
  return s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);
}

// ---- toolbar, status, theme --------------------------------------------

function drawStatus() {
  const { summary, status } = controller.state;
  $("title").textContent = summary ? `${summary.name}${status?.dirty ? " •" : ""}` : "";
  $("problems").textContent = status
    ? `${status.errors} errors, ${status.warnings} warnings`
    : "";
  $<HTMLButtonElement>("undo").disabled = !status?.can_undo;
  $<HTMLButtonElement>("redo").disabled = !status?.can_redo;
  $<HTMLButtonElement>("save").disabled = !status?.dirty;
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
  await run(controller.open(path));
}
$("open").addEventListener("click", async () => {
  const dir = await pickFolder({ directory: true, title: "Open a KpDbPlanner Project folder" });
  if (typeof dir === "string") await openPath(dir);
});
$("undo").addEventListener("click", () => run(api.undo()));
$("redo").addEventListener("click", () => run(api.redo()));
$("save").addEventListener("click", () => run(api.save()));
$("fit").addEventListener("click", () => canvas.fit());
window.addEventListener("keydown", (e) => {
  if (!(e.ctrlKey || e.metaKey)) return;
  if (e.key === "z") run(e.shiftKey ? api.redo() : api.undo());
  else if (e.key === "y") run(api.redo());
  else if (e.key === "s") {
    e.preventDefault();
    run(api.save());
  }
});

controller.subscribe(() => {
  drawScene();
  drawDetails();
  drawStatus();
});

// The event stream is the only way the frontend learns of changes.
api.onChange((ev) => run(controller.handleChange(ev)));
applyTheme();
api.startupPath().then((p) => (p ? openPath(p) : undefined));
