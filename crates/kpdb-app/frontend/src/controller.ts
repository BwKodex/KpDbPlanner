// The frontend side of ADR 0005. The Project lives in the Rust core; this
// controller holds only what is on screen (the summary, the scene being
// drawn, the details being shown), refetches it when a change event says it
// may be stale, and never edits any of it itself.
import type { ChangeEvent } from "./generated/ChangeEvent";
import type { ObjectDetails } from "./generated/ObjectDetails";
import type { ProjectSummary } from "./generated/ProjectSummary";
import type { Scene } from "./generated/Scene";
import type { Status } from "./generated/Status";
import { mark, resetMarks } from "./perfMarks";
import type { ThemeName } from "./generated/ThemeName";

/** The read side of the IPC surface (the edit commands are in `api.ts`). */
export interface Api {
  openProject(path: string): Promise<ProjectSummary>;
  summary(): Promise<ProjectSummary>;
  scene(theme: ThemeName): Promise<Scene>;
  objectDetails(id: string): Promise<ObjectDetails>;
}

export interface ViewState {
  summary: ProjectSummary | null;
  scene: Scene | null;
  details: ObjectDetails | null;
  status: Status | null;
}

export class Controller {
  state: ViewState = { summary: null, scene: null, details: null, status: null };
  private revision = 0;
  private selected: string | null = null;
  private listeners = new Set<() => void>();
  private sceneLoad: Promise<void> | null = null;
  private sceneStale = false;

  constructor(
    private api: Api,
    private theme: ThemeName,
  ) {}

  subscribe(fn: () => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  private notify() {
    this.listeners.forEach((fn) => fn());
  }

  async open(path: string): Promise<void> {
    resetMarks();
    mark("open:start");
    const summary = await this.api.openProject(path);
    mark("open:summary");
    this.revision = 0;
    this.selected = null;
    this.state = { summary, scene: null, details: null, status: summary.status };
    await this.refreshScene();
  }

  async setTheme(theme: ThemeName): Promise<void> {
    this.theme = theme;
    if (this.state.summary) await this.refreshScene();
  }

  async select(id: string | null): Promise<void> {
    this.selected = id;
    await this.refreshDetails();
  }

  /** Apply a change event from the core. Old or repeated events are ignored. */
  async handleChange(ev: ChangeEvent): Promise<void> {
    if (ev.revision <= this.revision) return;
    this.revision = ev.revision;
    this.state = { ...this.state, status: ev.status };
    if (ev.reset) {
      this.state = { ...this.state, summary: await this.api.summary() };
    }
    await this.refreshScene();
    if (this.selected !== null && (ev.reset || ev.changed_ids.includes(this.selected))) {
      await this.refreshDetails();
    }
    this.notify();
  }

  /**
   * Fetch the scene. Requests that arrive while one is in flight share one
   * follow-up fetch, so a burst of events costs at most two layouts.
   */
  private refreshScene(): Promise<void> {
    if (this.sceneLoad) {
      this.sceneStale = true;
      return this.sceneLoad;
    }
    this.sceneLoad = (async () => {
      do {
        this.sceneStale = false;
        const scene = await this.api.scene(this.theme);
        mark("open:scene");
        this.state = { ...this.state, scene };
        this.notify();
      } while (this.sceneStale);
    })().finally(() => {
      this.sceneLoad = null;
    });
    return this.sceneLoad;
  }

  private async refreshDetails(): Promise<void> {
    const id = this.selected;
    const details = id === null ? null : await this.api.objectDetails(id);
    if (id === this.selected) {
      this.state = { ...this.state, details };
      this.notify();
    }
  }
}
