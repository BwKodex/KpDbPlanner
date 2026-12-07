import { open as pickFolder, save as pickSaveFile } from "@tauri-apps/plugin-dialog";
import "katex/dist/katex.min.css";
import { api, terminalApi } from "./api";
import { initArrange } from "./arrange";
import { initTerminalPanel } from "./terminal/panel";
import { initPlansUi } from "./plans/ui";
import { Controller } from "./controller";
import { mark } from "./perfMarks";
import type { CommandError } from "./generated/CommandError";
import { runPerf } from "./canvas/smokePerf";
import { CanvasView } from "./canvas/view";
import { createGestureHooks } from "./canvas/gestures/wire";
import { showSkillSaved } from "./skillDialog";
import { initToolbar, setIcon, setTip, storageButton, themeButton } from "./toolbar";
import { Editing } from "./editing";
import { addRecent, loadRecent, removeRecent } from "./recent";
import { initPrint } from "./print/dialog";
import "./external/external.css";
import { externalApi } from "./external/api";
import { ExternalPanel } from "./external/panel";
import { DrillView } from "./drilldown/view";
import { ViewSwitch } from "./drilldown/switch";
import {
  effectiveTheme,
  loadPreference,
  nextPreference,
  savePreference,
  type ThemePreference,
} from "./theme";

/** The app setting that turns the pop-up of Table comments on or off (on by default). */
const COMMENT_POPUPS_SETTING = "comment_popups";
const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
initToolbar(document);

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
let fitOnNextScene = false;
let fitWhenShown = false;

const editing = new Editing({
  api,
  getState: () => controller.state,
  report: (text, isError = false) => say(text, isError),
  selectOnCanvas: (id) => {
    canvas.setSelected(id);
  },
  reveal: (id) => reveal(id),
});

// External changes, degraded mode and recovery (#32): its own module.
const external: ExternalPanel = new ExternalPanel({
  api: externalApi,
  root: $("external-panel"),
  navigate: (id) => void editing.navigate(id),
  highlight: (ids) => canvas.setHighlight(ids),
  report: (text, isError = false) => say(text, isError),
  onRemoved: (ids) => {
    if (canvas.selectedId !== null && ids.includes(canvas.selectedId)) void selectNode(null);
  },
});
externalApi.onFilesChanged((c) => external.handleDiskChange(c));
externalApi.onWatchDegraded((d) => external.handleDegraded(d.reason));
window.addEventListener("focus", () => void external.handleFocus());

// ---- canvas -------------------------------------------------------------

const wrap = $("canvas-wrap");
const empty = document.createElement("div");
empty.id = "empty";
empty.textContent = "Open a Project folder to see it here.";
wrap.appendChild(empty);

const canvas = new CanvasView(wrap, {
  scene: () => controller.state.scene,
  api,
  onCommentPopups: (on) => void api.setSetting(COMMENT_POPUPS_SETTING, on).catch(() => {}),
  onSelect: (id) => selectNode(id),
  run: (p) => run(p),
  gestures: createGestureHooks({
    api,
    scene: () => controller.state.scene,
    run: async (p) => void (await run(p)),
    say: (text, isError = false) => say(text, isError),
  }),
});
window.addEventListener("resize", () => canvas.redraw());
api
  .getSetting(COMMENT_POPUPS_SETTING)
  .then((v) => canvas.setCommentPopups(v !== false))
  .catch(() => {});

// ---- drill-down (#34): the alternative view; its own module -------------

const drillWrap = $("drill-wrap");
let selection: string | null = null;
const drill = new DrillView(drillWrap, {
  api,
  onSelect: (id) => {
    canvas.setSelected(id);
    void selectNode(id);
  },
  run: async (p) => void (await run(p)),
});
/** The view button shows the view a click leads to. */
function showViewToggle(current: "canvas" | "drill") {
  const b = $("view-toggle");
  if (current === "canvas") {
    setIcon(b, "drilldown");
    setTip(b, "Switch to the drill-down view");
  } else {
    setIcon(b, "canvas");
    setTip(b, "Switch to the canvas view");
  }
}
const viewSwitch = new ViewSwitch(api, {
  showCanvas: () => {
    drillWrap.hidden = true;
    wrap.hidden = false;
    showViewToggle("canvas");
    canvas.setSelected(selection);
    if (fitWhenShown) {
      fitWhenShown = false;
      canvas.fit();
    } else canvas.redraw();
    const focus = selection ?? drill.group;
    if (focus) reveal(focus);
  },
  showDrill: (group) => {
    wrap.hidden = true;
    drillWrap.hidden = false;
    showViewToggle("drill");
    drill.setSelected(selection);
    void run(drill.show(group));
  },
});
$("view-toggle").addEventListener("click", () =>
  run(viewSwitch.toggle(selection, controller.state.scene?.nodes ?? [])),
);

let perfStarted = false;
function drawScene() {
  const scene = controller.state.scene;
  empty.hidden = !!controller.state.summary;
  if (scene && fitOnNextScene && wrap.hidden) {
    // the canvas has no size while the drill-down is shown: fit when it returns
    fitOnNextScene = false;
    fitWhenShown = true;
  } else if (scene && fitOnNextScene) {
    fitOnNextScene = false;
    canvas.fit();
  } else canvas.sceneChanged();
  if (scene) mark("open:drawn");
  if (viewSwitch.mode === "drilldown" && controller.state.summary) void run(drill.refresh());
  if (scene && scene.nodes.length > 0 && !perfStarted) {
    perfStarted = true;
    api.smokeMode().then((m) => {
      if (m === "perf") void runPerf(canvas, scene, api, controller, { w: wrap.clientWidth, h: wrap.clientHeight });
    });
  }
  if (scene && scene.nodes.length > 0) {
    // no-op unless the app runs under KPDB_SMOKE (see shell.rs)
    api.smokeReport(wrap.querySelectorAll(".node").length, document.documentElement.dataset.theme ?? "");
  }
}

let selectedId: string | null = null;
async function selectNode(id: string | null) {
  selection = id;
  selectedId = id;
  // The canvas draws its own selection (Groups too, for hide and collapse).
  await run(editing.inspect(id));
}

/** Centre the canvas on a node (used when the problems panel navigates). */
function reveal(id: string) {
  const n = controller.state.scene?.nodes.find((x) => x.id === id);
  if (!n) return;
  canvas.reveal(id);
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
async function run(p: Promise<unknown>): Promise<boolean> {
  try {
    await p;
    say("");
    return true;
  } catch (e) {
    const err = e as CommandError;
    say(err.diagnostics ? err.diagnostics.map((d) => `${d.code}: ${d.message}`).join("; ") : String(e), true);
    return false;
  }
}

function applyTheme() {
  const theme = effectiveTheme(preference, darkQuery.matches);
  document.documentElement.dataset.theme = theme;
  const btn = themeButton(preference, nextPreference(preference));
  setIcon($("theme"), btn.icon);
  setTip($("theme"), btn.tip);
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
  canvas.setSelected(null);
  canvas.setHighlight(new Set());
  external.reset();
  selection = null;
  try {
    await Promise.all([controller.open(path), editing.inspect(null)]);
    say("");
    addRecent(path);
    void external.offerRecovery();
    await run(viewSwitch.load(null, controller.state.scene?.nodes ?? []));
  } catch (e) {
    // a Project that cannot be read into a model: list why instead of a canvas
    const err = e as CommandError;
    if (!err.diagnostics) removeRecent(path); // the folder is gone or unreadable
    if (err.diagnostics) external.showOpenFailure(err);
    say(err.diagnostics ? err.diagnostics.map((d) => `${d.code}: ${d.message}`).join("; ") : String(e), true);
  }
}
$("open").addEventListener("click", async () => {
  const dir = await pickFolder({ directory: true, title: "Open a KpDbPlanner Project folder" });
  if (typeof dir === "string") await openPath(dir);
});
// ---- recent Projects: a menu under the toolbar button --------------------

const recentBtn = $("recent");
const recentMenu = $("recent-menu");
function closeRecent() {
  recentMenu.hidden = true;
  recentBtn.setAttribute("aria-expanded", "false");
}
recentBtn.addEventListener("click", (e) => {
  e.stopPropagation();
  if (!recentMenu.hidden) return closeRecent();
  recentMenu.replaceChildren();
  const list = loadRecent();
  if (list.length === 0) {
    const none = document.createElement("div");
    none.className = "recent-empty";
    none.textContent = "No recent Projects yet";
    recentMenu.append(none);
  }
  for (const p of list) {
    const item = document.createElement("button");
    item.type = "button";
    item.className = "recent-item";
    item.setAttribute("role", "menuitem");
    const name = p.split(/[\\/]/).filter(Boolean).pop() ?? p;
    const strong = document.createElement("strong");
    strong.textContent = name;
    const rest = document.createElement("span");
    rest.textContent = p;
    item.append(strong, rest);
    item.addEventListener("click", () => {
      closeRecent();
      void openPath(p);
    });
    recentMenu.append(item);
  }
  recentMenu.hidden = false;
  recentBtn.setAttribute("aria-expanded", "true");
});
document.addEventListener("click", closeRecent);
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") closeRecent();
});

$("new-project").addEventListener("click", async () => {
  const dir = await pickFolder({
    directory: true,
    canCreateDirectories: true,
    title: "Choose or create a folder for the new Project",
  });
  if (typeof dir !== "string") return;
  try {
    await api.newProject(dir, null);
  } catch (e) {
    const err = e as CommandError;
    say(err.diagnostics ? err.diagnostics.map((d) => `${d.code}: ${d.message}`).join("; ") : String(e), true);
    return;
  }
  await openPath(dir);
});
// Save the Agent skill into the repository: pick the skills folder (starting at the
// default), the core saves, then the instruction block is shown with a Copy button.
$("save-skill").addEventListener("click", async () => {
  if (!controller.state.summary) return;
  let defaultPath: string | undefined;
  try {
    defaultPath = await api.skillDefaultDestination();
  } catch {
    defaultPath = undefined;
  }
  const dir = await pickFolder({
    directory: true,
    canCreateDirectories: true,
    title: "Choose the folder your agent reads skills from",
    defaultPath,
  });
  if (typeof dir !== "string") return;
  try {
    const saved = await api.saveSkill(dir);
    say("");
    showSkillSaved($("skill-dialog"), saved, { copy: (text) => navigator.clipboard.writeText(text) });
  } catch (e) {
    const err = e as CommandError;
    say(err.diagnostics ? err.diagnostics.map((d) => `${d.code}: ${d.message}`).join("; ") : String(e), true);
  }
});
$("fit").addEventListener("click", () => canvas.fit());

// Export the schema as DBML: pick a file, the core writes the open Project (unsaved edits included).
$("export-dbml").addEventListener("click", async () => {
  const name = controller.state.summary?.name ?? "schema";
  const path = await pickSaveFile({
    title: "Export the schema as DBML",
    defaultPath: `${name}.dbml`,
    filters: [{ name: "DBML", extensions: ["dbml"] }],
  });
  if (typeof path !== "string") return;
  if (await run(api.exportDbml(path))) say(`Exported the schema to ${path}.`);
});

// Storage: one file, or a file per Group. The click converts the Project on disk.
let storageNow: string | null = null;
function showStorage() {
  const b = storageButton(storageNow);
  const el = $("storage") as HTMLButtonElement;
  setIcon(el, b.icon);
  setTip(el, b.tip);
  el.disabled = b.disabled;
}
async function refreshStorage() {
  try {
    storageNow = controller.state.summary ? await api.storage() : null;
  } catch {
    storageNow = null;
  }
  showStorage();
}
$("storage").addEventListener("click", async () => {
  if (!storageNow) return;
  const to = storageNow === "split" ? "single" : "split";
  const ok = await run(api.setStorage(to));
  if (ok) say(`The Project is now stored as ${to === "split" ? "a file per Group" : "one file"}.`);
  await refreshStorage();
});
let storageFor: string | null | undefined;
controller.subscribe(() => {
  const path = controller.state.summary?.path ?? null;
  if (path !== storageFor) {
    storageFor = path;
    void refreshStorage();
  }
  ($("export-dbml") as HTMLButtonElement).disabled = !controller.state.summary;
  ($("save-skill") as HTMLButtonElement).disabled = !controller.state.summary;
  drawScene();
  drawStatus();
  editing.refresh();
  external.setStatus(controller.state.status);
  plansUi.setDirty(!!controller.state.status?.dirty);
});

// Auto-arrange (#50): button, confirmation, progress and result dialog.
initArrange({
  button: $("arrange"),
  dialog: $("arrange-dialog"),
  scene: () => controller.state.scene,
  selectedId: () => selectedId,
});

// Printing (#51): its own module (print/), which adds the toolbar button.
initPrint({
  scene: (t) => api.scene(t),
  tableFields: (ids) => api.tableFields(ids),
  summary: () => controller.state.summary,
  selectedGroup: () => {
    const n = controller.state.scene?.nodes.find((x) => x.id === canvas.selectedId);
    return n?.kind === "group" ? n.id : null;
  },
  say,
});

// Import and sync (#48): its own modules; main only wires the button in.
const plansUi = initPlansUi({
  overlay: $("plans-overlay"),
  say,
  isProjectOpen: () => !!controller.state.summary,
  saveProject: () => editing.save(),
  projectDir: () => controller.state.summary?.path ?? null,
  pick: async (what, title) => {
    const dir = controller.state.summary?.path;
    const picked = await pickFolder({ directory: what === "folder", multiple: false, title, defaultPath: dir });
    return typeof picked === "string" ? picked : null;
  },
});
$("plans-open").addEventListener("click", () => plansUi.open());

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
