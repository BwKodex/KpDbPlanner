// Wires the import/sync dialog into the page: a modal with three tabs
// (Import & sync, Connections, Project sections). `main.ts` only calls
// `initPlansUi` and forwards the toolbar button.
import "./plans.css";
import { ConnectionsPanel } from "../connections/panel";
import { SectionsPanel } from "../connections/sections";
import { connectionsApi, plansApi, sectionsApi } from "./api";
import { PlanPanel } from "./panel";

export function initPlansUi(opts: {
  overlay: HTMLElement;
  say: (text: string, isError?: boolean) => void;
  isProjectOpen: () => boolean;
}) {
  const { overlay, say } = opts;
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
    </div>`;
  const pane = (n: string) => overlay.querySelector<HTMLElement>(`[data-pane=${n}]`)!;

  const sections = new SectionsPanel(pane("sections"), sectionsApi, { say, changed: () => void plan.loadSections() });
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
  };
  overlay.querySelector(".plans-close")!.addEventListener("click", close);
  overlay.addEventListener("keydown", (e) => {
    if (e.key === "Escape") close();
  });

  return {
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
