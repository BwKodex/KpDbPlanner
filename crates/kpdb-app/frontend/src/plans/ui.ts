// Wires the import/sync dialog into the page: a modal with three tabs
// (Import & sync, Connections, Project sections). `main.ts` only calls
// `initPlansUi` and forwards the toolbar button.
import "./plans.css";
import { ConnectionsPanel } from "../connections/panel";
import { SectionsPanel } from "../connections/sections";
import type { Browse } from "../connections/sourceHelp";
import { connectionsApi, plansApi, sectionsApi } from "./api";
import { PlanPanel } from "./panel";

export function initPlansUi(opts: {
  overlay: HTMLElement;
  say: (text: string, isError?: boolean) => void;
  isProjectOpen: () => boolean;
  /** Save the Project (the same as the toolbar's Save, with its confirmations). */
  saveProject?: () => Promise<void>;
  /** The Project folder, to store picked paths relative to it. */
  projectDir?: () => string | null;
  /** A file or folder chooser; `null` when cancelled. */
  pick?: (what: Exclude<Browse, null>, title: string) => Promise<string | null>;
}) {
  const { overlay } = opts;
  overlay.innerHTML = `
    <div class="plans-dialog" role="dialog" aria-modal="true" aria-label="Import and sync">
      <div class="plans-tabs" role="tablist">
        <button type="button" data-tab="run" class="active">Import &amp; sync</button>
        <button type="button" data-tab="connections">Connections</button>
        <button type="button" data-tab="sections">Project sections</button>
        <button type="button" class="plans-close" title="Close">Close</button>
      </div>
      <div class="plans-pane" data-pane="run"></div>
      <div class="plans-pane" data-pane="connections" hidden></div>
      <div class="plans-pane" data-pane="sections" hidden></div>
      <div class="plans-status" role="status" aria-live="polite">
        <span class="msg"></span>
        <button type="button" class="b-save-project" hidden>Save Project</button>
      </div>
    </div>`;
  // The page's own message line sits under this dialog, so what the panes say
  // (an edit was refused, a Source was saved) is shown here as well.
  const msgEl = overlay.querySelector<HTMLElement>(".plans-status .msg")!;
  const say = (text: string, isError?: boolean) => {
    msgEl.textContent = text;
    msgEl.classList.toggle("error", !!isError);
    opts.say(text, isError);
  };
  const saveBtn = overlay.querySelector<HTMLButtonElement>(".b-save-project")!;
  saveBtn.addEventListener("click", () => {
    if (!opts.saveProject) return;
    saveBtn.disabled = true;
    opts
      .saveProject()
      .then(() => say("Project saved."))
      .catch((e) => say(String(e), true))
      .finally(() => (saveBtn.disabled = false));
  });
  const pane = (n: string) => overlay.querySelector<HTMLElement>(`[data-pane=${n}]`)!;

  const sections = new SectionsPanel(pane("sections"), sectionsApi, {
    say,
    changed: () => void plan.loadSections(),
    projectDir: opts.projectDir,
    pick: opts.pick,
  });
  const plan: PlanPanel = new PlanPanel(pane("run"), plansApi, {
    say,
    sections: () => sectionsApi.sections(),
  });
  const connections = new ConnectionsPanel(pane("connections"), connectionsApi, { say });

  const show = (name: string) => {
    for (const b of overlay.querySelectorAll<HTMLButtonElement>("[data-tab]")) {
      b.classList.toggle("active", b.dataset.tab === name);
    }
    for (const p of overlay.querySelectorAll<HTMLElement>("[data-pane]")) p.hidden = p.dataset.pane !== name;
    if (name === "run") void plan.loadSections();
    if (name === "sections") void sections.reload();
    if (name === "connections") void connections.reload();
  };
  for (const b of overlay.querySelectorAll<HTMLButtonElement>("[data-tab]")) {
    b.addEventListener("click", () => show(b.dataset.tab!));
  }
  const close = () => {
    overlay.hidden = true;
    msgEl.textContent = "";
  };
  overlay.querySelector(".plans-close")!.addEventListener("click", close);
  overlay.addEventListener("keydown", (e) => {
    if (e.key === "Escape") close();
  });

  return {
    /** Whether the Project has unsaved changes: shows the Save Project button. */
    setDirty(dirty: boolean) {
      saveBtn.hidden = !dirty || !opts.saveProject;
    },
    open() {
      if (!opts.isProjectOpen()) {
        say("Open a Project first.", true);
        return;
      }
      overlay.hidden = false;
      show("run");
    },
    close,
  };
}
