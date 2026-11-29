// The Tauri IPC surface. Every call goes to the Rust core; see
// `src/shell.rs` for the handlers and the README notes in the PR for the
// event names. Rejected commands reject with a `CommandError`.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { Api } from "./controller";
import type { ChangeEvent } from "./generated/ChangeEvent";
import type { DiagnosticDto } from "./generated/DiagnosticDto";
import type { ObjectDetails } from "./generated/ObjectDetails";
import type { TableFields } from "./generated/TableFields";
import type { ProjectSummary } from "./generated/ProjectSummary";
import type { Scene } from "./generated/Scene";
import type { ThemeName } from "./generated/ThemeName";

/** Event names; must match `PROJECT_CHANGED` and `PROJECT_OPENED` in shell.rs. */
export const PROJECT_CHANGED = "project-changed";
export const PROJECT_OPENED = "project-opened";

export const api: Api & {
  startupPath(): Promise<string | null>;
  smokeMode(): Promise<string | null>;
  smokeText(text: string): Promise<void>;
  smokeReport(drawnNodes: number, theme: string): Promise<void>;
  diagnostics(): Promise<DiagnosticDto[]>;
  moveNode(id: string, x: number, y: number, drag: boolean): Promise<ChangeEvent>;
  setCollapsed(id: string, collapsed: boolean): Promise<ChangeEvent>;
  setHidden(ids: string[], hidden: boolean): Promise<ChangeEvent>;
  endDrag(): Promise<void>;
  tableFields(ids: string[]): Promise<TableFields[]>;
  undo(): Promise<ChangeEvent>;
  redo(): Promise<ChangeEvent>;
  save(): Promise<ChangeEvent>;
  reload(): Promise<ChangeEvent>;
  onChange(fn: (ev: ChangeEvent) => void): Promise<UnlistenFn>;
} = {
  openProject: (path) => invoke<ProjectSummary>("open_project", { path }),
  startupPath: () => invoke<string | null>("startup_path"),
  smokeMode: () => invoke<string | null>("smoke_mode"),
  smokeText: (text) => invoke<void>("smoke_text", { text }),
  smokeReport: (drawnNodes, theme) => invoke<void>("smoke_report", { drawnNodes, theme }),
  summary: () => invoke<ProjectSummary>("summary"),
  scene: (theme: ThemeName) => invoke<Scene>("scene", { theme }),
  objectDetails: (id) => invoke<ObjectDetails>("object_details", { id }),
  diagnostics: () => invoke<DiagnosticDto[]>("diagnostics"),
  moveNode: (id, x, y, drag) => invoke<ChangeEvent>("move_node", { id, x, y, drag }),
  setCollapsed: (id, collapsed) => invoke<ChangeEvent>("set_collapsed", { id, collapsed }),
  setHidden: (ids, hidden) => invoke<ChangeEvent>("set_hidden", { ids, hidden }),
  endDrag: () => invoke<void>("end_drag"),
  tableFields: (ids) => invoke<TableFields[]>("table_fields", { ids }),
  undo: () => invoke<ChangeEvent>("undo"),
  redo: () => invoke<ChangeEvent>("redo"),
  save: () => invoke<ChangeEvent>("save"),
  reload: () => invoke<ChangeEvent>("reload"),
  onChange: (fn) => listen<ChangeEvent>(PROJECT_CHANGED, (e) => fn(e.payload)),
};
