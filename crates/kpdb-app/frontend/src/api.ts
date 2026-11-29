// The Tauri IPC surface. Every call goes to the Rust core; see
// `src/shell.rs` for the handlers and the README notes in the PR for the
// event names. Rejected commands reject with a `CommandError`.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { Api } from "./controller";
import type { ChangeEvent } from "./generated/ChangeEvent";
import type { DiagnosticDto } from "./generated/DiagnosticDto";
import type { EditRequest } from "./generated/EditRequest";
import type { Impact } from "./generated/Impact";
import type { Inspector } from "./generated/Inspector";
import type { ObjectDetails } from "./generated/ObjectDetails";
import type { ProjectSummary } from "./generated/ProjectSummary";
import type { Scene } from "./generated/Scene";
import type { ThemeName } from "./generated/ThemeName";

/** Event names; must match `PROJECT_CHANGED` and `PROJECT_OPENED` in shell.rs. */
export const PROJECT_CHANGED = "project-changed";
export const PROJECT_OPENED = "project-opened";

export const api: Api & {
  startupPath(): Promise<string | null>;
  smokeReport(drawnNodes: number, theme: string): Promise<void>;
  diagnostics(): Promise<DiagnosticDto[]>;
  moveNode(id: string, x: number, y: number, drag: boolean): Promise<ChangeEvent>;
  setCollapsed(id: string, collapsed: boolean): Promise<ChangeEvent>;
  undo(): Promise<ChangeEvent>;
  redo(): Promise<ChangeEvent>;
  save(): Promise<ChangeEvent>;
  reload(): Promise<ChangeEvent>;
  edit(request: EditRequest): Promise<ChangeEvent>;
  inspector(id: string): Promise<Inspector>;
  impact(id: string): Promise<Impact>;
  changedOnDisk(): Promise<string[]>;
  saveOverwriting(): Promise<ChangeEvent>;
  getSetting(key: string): Promise<unknown>;
  setSetting(key: string, value: unknown): Promise<void>;
  onChange(fn: (ev: ChangeEvent) => void): Promise<UnlistenFn>;
} = {
  openProject: (path) => invoke<ProjectSummary>("open_project", { path }),
  startupPath: () => invoke<string | null>("startup_path"),
  smokeReport: (drawnNodes, theme) => invoke<void>("smoke_report", { drawnNodes, theme }),
  summary: () => invoke<ProjectSummary>("summary"),
  scene: (theme: ThemeName) => invoke<Scene>("scene", { theme }),
  objectDetails: (id) => invoke<ObjectDetails>("object_details", { id }),
  diagnostics: () => invoke<DiagnosticDto[]>("diagnostics"),
  moveNode: (id, x, y, drag) => invoke<ChangeEvent>("move_node", { id, x, y, drag }),
  setCollapsed: (id, collapsed) => invoke<ChangeEvent>("set_collapsed", { id, collapsed }),
  undo: () => invoke<ChangeEvent>("undo"),
  redo: () => invoke<ChangeEvent>("redo"),
  save: () => invoke<ChangeEvent>("save"),
  reload: () => invoke<ChangeEvent>("reload"),
  edit: (request) => invoke<ChangeEvent>("edit", { request }),
  inspector: (id) => invoke<Inspector>("inspector", { id }),
  impact: (id) => invoke<Impact>("impact", { id }),
  changedOnDisk: () => invoke<string[]>("changed_on_disk"),
  saveOverwriting: () => invoke<ChangeEvent>("save_overwriting"),
  getSetting: (key) => invoke<unknown>("get_setting", { key }),
  setSetting: (key, value) => invoke<void>("set_setting", { key, value }),
  onChange: (fn) => listen<ChangeEvent>(PROJECT_CHANGED, (e) => fn(e.payload)),
};
