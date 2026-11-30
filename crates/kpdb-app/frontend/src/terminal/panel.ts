// The terminal panel: tab strip, preset menu and one xterm.js view per tab.
// State lives in `TerminalTabs`; the shells live in the Rust core. This file
// is only DOM glue and is checked by the real-app smoke run, not unit tests.
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import "./terminal.css";
import type { CommandError } from "../generated/CommandError";
import type { TerminalPreset } from "../generated/TerminalPreset";
import { TerminalTabs, type TerminalApi } from "./tabs";

export interface PanelEvents {
  onOutput(fn: (ev: { id: number; data: string }) => void): Promise<unknown>;
  onExit(fn: (ev: { id: number; code: number | null }) => void): Promise<unknown>;
}

interface View {
  term: Terminal;
  fit: FitAddon;
  el: HTMLElement;
}

const LIGHT = { background: "#f6f7fb", foreground: "#151b2c", cursor: "#d96a00", selectionBackground: "#bcd3f5" };
const DARK = { background: "#0b101b", foreground: "#f0f6fc", cursor: "#ffa733", selectionBackground: "#24456f" };

export function initTerminalPanel(opts: {
  container: HTMLElement;
  api: TerminalApi & PanelEvents;
  isProjectOpen: () => boolean;
  say: (text: string, isError?: boolean) => void;
}) {
  const { container, api } = opts;
  const views = new Map<number, View>();
  const tabs = new TerminalTabs(api, () => render());

  container.innerHTML = `
    <div class="term-bar">
      <div class="term-tabs" role="tablist"></div>
      <button type="button" class="term-new" title="New terminal">+</button>
      <select class="term-presets" title="Run a saved preset"></select>
      <button type="button" class="term-save" title="Save a preset">Save preset…</button>
      <button type="button" class="term-hide" title="Hide the terminal">×</button>
    </div>
    <form class="term-form" hidden>
      <input name="name" placeholder="Preset name" required />
      <input name="command" placeholder="Command, e.g. claude" required />
      <button type="submit">Save</button>
      <button type="button" class="term-delete">Delete</button>
    </form>
    <div class="term-views"></div>`;
  const q = <T extends Element>(s: string) => container.querySelector(s) as T;
  const tabStrip = q<HTMLElement>(".term-tabs");
  const viewHost = q<HTMLElement>(".term-views");
  const presetSelect = q<HTMLSelectElement>(".term-presets");
  const form = q<HTMLFormElement>(".term-form");
  let presets: TerminalPreset[] = [];

  const theme = () => (document.documentElement.dataset.theme === "dark" ? DARK : LIGHT);
  new MutationObserver(() => views.forEach((v) => (v.term.options.theme = theme()))).observe(
    document.documentElement,
    { attributes: true, attributeFilter: ["data-theme"] },
  );

  const fail = (e: unknown) => {
    const err = e as CommandError;
    opts.say(err.diagnostics ? err.diagnostics.map((d) => `${d.code}: ${d.message}`).join("; ") : String(e), true);
  };

  function showActive() {
    for (const [id, v] of views) v.el.hidden = id !== tabs.activeId;
    const active = tabs.activeId === null ? undefined : views.get(tabs.activeId);
    if (active) requestAnimationFrame(() => (fitView(tabs.activeId!, active), active.term.focus()));
  }

  function fitView(id: number, v: View) {
    if (v.el.hidden || container.hidden) return;
    v.fit.fit();
    api.resize(id, v.term.rows, v.term.cols).catch(() => {});
  }

  function render() {
    tabStrip.innerHTML = "";
    for (const t of tabs.tabs) {
      const b = document.createElement("button");
      b.type = "button";
      b.className = "term-tab" + (t.id === tabs.activeId ? " active" : "") + (t.exited ? " exited" : "");
      b.setAttribute("role", "tab");
      b.textContent = t.exited ? `${t.title} (ended)` : t.title;
      b.addEventListener("click", () => tabs.activate(t.id));
      const x = document.createElement("span");
      x.className = "term-tab-close";
      x.textContent = "×";
      x.title = "Close this terminal";
      x.addEventListener("click", (e) => {
        e.stopPropagation();
        closeTab(t.id);
      });
      b.appendChild(x);
      tabStrip.appendChild(b);
    }
    showActive();
  }

  async function closeTab(id: number) {
    const v = views.get(id);
    views.delete(id);
    v?.term.dispose();
    v?.el.remove();
    await tabs.close(id).catch(fail);
    if (tabs.tabs.length === 0) hide();
  }

  /** Start a tab (optionally running a preset). */
  async function addTab(preset?: TerminalPreset) {
    if (!opts.isProjectOpen()) {
      opts.say("Open a Project to use the terminal.", true);
      return;
    }
    show(false);
    const el = document.createElement("div");
    el.className = "term-view";
    viewHost.appendChild(el);
    const term = new Terminal({ fontSize: 13, cursorBlink: true, theme: theme(), scrollback: 5000 });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(el);
    fit.fit();
    try {
      const tab = preset
        ? await tabs.runPreset(preset, term.rows, term.cols)
        : await tabs.newTab(term.rows, term.cols);
      views.set(tab.id, { term, fit, el });
      tabs.subscribe(tab.id, (d) => term.write(d));
      term.onData((d) => api.write(tab.id, d).catch(() => {}));
      showActive();
    } catch (e) {
      term.dispose();
      el.remove();
      fail(e);
    }
  }

  async function loadPresets() {
    try {
      presets = await api.presets();
    } catch (e) {
      fail(e);
      presets = [];
    }
    presetSelect.innerHTML =
      `<option value="">Presets…</option>` +
      presets.map((p, i) => `<option value="${i}">${esc(p.name)}: ${esc(p.command)}</option>`).join("");
  }
  const esc = (s: string) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);

  function show(openFirst = true) {
    container.hidden = false;
    void loadPresets();
    if (openFirst && tabs.tabs.length === 0) void addTab();
    else showActive();
  }
  function hide() {
    container.hidden = true;
  }

  q<HTMLButtonElement>(".term-new").addEventListener("click", () => void addTab());
  q<HTMLButtonElement>(".term-hide").addEventListener("click", hide);
  q<HTMLButtonElement>(".term-save").addEventListener("click", () => (form.hidden = !form.hidden));
  presetSelect.addEventListener("change", () => {
    const p = presets[Number(presetSelect.value)];
    presetSelect.value = "";
    if (p) void addTab(p);
  });
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    const data = new FormData(form);
    try {
      await api.savePreset({ name: String(data.get("name")).trim(), command: String(data.get("command")).trim() });
      form.reset();
      form.hidden = true;
      await loadPresets();
    } catch (err) {
      fail(err);
    }
  });
  q<HTMLButtonElement>(".term-delete").addEventListener("click", async () => {
    const name = String(new FormData(form).get("name")).trim();
    if (!name) return opts.say("Type the name of the preset to delete.", true);
    try {
      await api.deletePreset(name);
      await loadPresets();
    } catch (err) {
      fail(err);
    }
  });

  new ResizeObserver(() => {
    if (tabs.activeId !== null) {
      const v = views.get(tabs.activeId);
      if (v) fitView(tabs.activeId, v);
    }
  }).observe(viewHost);

  void api.onOutput((ev) => tabs.handleOutput(ev));
  void api.onExit((ev) => tabs.handleExit(ev));

  return {
    toggle() {
      if (container.hidden) show();
      else hide();
    },
  };
}
