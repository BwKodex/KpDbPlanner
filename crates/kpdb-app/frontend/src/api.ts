// The Tauri IPC surface. Every call goes to the Rust core; see
// `src/shell.rs` for the handlers and the README notes in the PR for the
// event names. Rejected commands reject with a `CommandError`.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { Api } from "./controller";
import type { SkillSaved } from "./generated/SkillSaved";
import type { ChangeEvent } from "./generated/ChangeEvent";
import type { DiagnosticDto } from "./generated/DiagnosticDto";
import type { EditRequest } from "./generated/EditRequest";
import type { Impact } from "./generated/Impact";
import type { Inspector } from "./generated/Inspector";
import type { NodeMove } from "./generated/NodeMove";
import type { ObjectDetails } from "./generated/ObjectDetails";
import type { LinkDetails } from "./generated/LinkDetails";
import type { TableFields } from "./generated/TableFields";
import type { ProjectSummary } from "./generated/ProjectSummary";
import type { Scene } from "./generated/Scene";
import type { SceneUpdate } from "./generated/SceneUpdate";
import type { ThemeName } from "./generated/ThemeName";
import type { DrillDown } from "./generated/DrillDown";
import type { ViewMode } from "./generated/ViewMode";
import type { DiskChange } from "./generated/DiskChange";
import type { TerminalExit } from "./generated/TerminalExit";
import type { TerminalInfo } from "./generated/TerminalInfo";
import type { TerminalOutput } from "./generated/TerminalOutput";
import type { TerminalPreset } from "./generated/TerminalPreset";
import type { TerminalApi } from "./terminal/tabs";

/** Event names; must match `PROJECT_CHANGED` and `PROJECT_OPENED` in shell.rs. */
export const PROJECT_CHANGED = "project-changed";
export const PROJECT_OPENED = "project-opened";

export const api: Api & {
  scene(theme: ThemeName): Promise<Scene>;
  newProject(path: string, name: string | null): Promise<ProjectSummary>;
  skillDefaultDestination(): Promise<string>;
  saveSkill(destination: string | null): Promise<SkillSaved>;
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
  linkDetails(from: string, to: string, kind: string, name: string): Promise<LinkDetails>;
  drillDown(group: string | null): Promise<DrillDown>;
  viewMode(): Promise<ViewMode>;
  setViewMode(mode: ViewMode): Promise<void>;
  undo(): Promise<ChangeEvent>;
  redo(): Promise<ChangeEvent>;
  save(): Promise<ChangeEvent>;
  reload(): Promise<ChangeEvent>;
  storage(): Promise<string>;
  setStorage(to: string): Promise<ChangeEvent>;
  exportDbml(path: string): Promise<void>;
  edit(request: EditRequest): Promise<ChangeEvent>;
  inspector(id: string): Promise<Inspector>;
  impact(id: string): Promise<Impact>;
  // canvas editing gestures (#35)
  moveNodes(moves: NodeMove[], drag: boolean): Promise<ChangeEvent>;
  dropIntoGroup(moves: NodeMove[], to: string | null): Promise<ChangeEvent>;
  addTableAt(group: string | null, x: number, y: number): Promise<ChangeEvent>;
  addGroupAt(id: string | null, parent: string | null, x: number, y: number): Promise<ChangeEvent>;
  setCollapsedMany(ids: string[], collapsed: boolean): Promise<ChangeEvent>;
  impactMany(ids: string[]): Promise<Impact>;
  changedOnDisk(): Promise<string[]>;
  saveOverwriting(): Promise<ChangeEvent>;
  getSetting(key: string): Promise<unknown>;
  setSetting(key: string, value: unknown): Promise<void>;
  onChange(fn: (ev: ChangeEvent) => void): Promise<UnlistenFn>;
} = {
  openProject: (path) => invoke<ProjectSummary>("open_project", { path }),
  newProject: (path, name) => invoke<ProjectSummary>("new_project", { path, name }),
  skillDefaultDestination: () => invoke<string>("skill_default_destination"),
  saveSkill: (destination) => invoke<SkillSaved>("save_skill", { destination }),
  startupPath: () => invoke<string | null>("startup_path"),
  smokeMode: () => invoke<string | null>("smoke_mode"),
  smokeText: (text) => invoke<void>("smoke_text", { text }),
  smokeReport: (drawnNodes, theme) => invoke<void>("smoke_report", { drawnNodes, theme }),
  summary: () => invoke<ProjectSummary>("summary"),
  scene: (theme: ThemeName) => invoke<Scene>("scene", { theme }),
  sceneUpdate: (theme, have) => invoke<SceneUpdate>("scene_update", { theme, have }),
  objectDetails: (id) => invoke<ObjectDetails>("object_details", { id }),
  diagnostics: () => invoke<DiagnosticDto[]>("diagnostics"),
  moveNode: (id, x, y, drag) => invoke<ChangeEvent>("move_node", { id, x, y, drag }),
  setCollapsed: (id, collapsed) => invoke<ChangeEvent>("set_collapsed", { id, collapsed }),
  setHidden: (ids, hidden) => invoke<ChangeEvent>("set_hidden", { ids, hidden }),
  endDrag: () => invoke<void>("end_drag"),
  tableFields: (ids) => invoke<TableFields[]>("table_fields", { ids }),
  linkDetails: (from, to, kind, name) => invoke<LinkDetails>("link_details", { from, to, kind, name }),
  drillDown: (group) => invoke<DrillDown>("drill_down", { group }),
  viewMode: () => invoke<ViewMode>("view_mode"),
  setViewMode: (mode) => invoke<void>("set_view_mode", { mode }),
  undo: () => invoke<ChangeEvent>("undo"),
  redo: () => invoke<ChangeEvent>("redo"),
  save: () => invoke<ChangeEvent>("save"),
  reload: () => invoke<ChangeEvent>("reload"),
  storage: () => invoke<string>("storage"),
  setStorage: (to) => invoke<ChangeEvent>("set_storage", { to }),
  exportDbml: (path) => invoke<void>("export_dbml", { path }),
  edit: (request) => invoke<ChangeEvent>("edit", { request }),
  inspector: (id) => invoke<Inspector>("inspector", { id }),
  impact: (id) => invoke<Impact>("impact", { id }),
  moveNodes: (moves, drag) => invoke<ChangeEvent>("move_nodes", { moves, drag }),
  dropIntoGroup: (moves, to) => invoke<ChangeEvent>("drop_into_group", { moves, to }),
  addTableAt: (group, x, y) => invoke<ChangeEvent>("add_table_at", { group, x, y }),
  addGroupAt: (id, parent, x, y) => invoke<ChangeEvent>("add_group_at", { id, parent, x, y }),
  setCollapsedMany: (ids, collapsed) => invoke<ChangeEvent>("set_collapsed_many", { ids, collapsed }),
  impactMany: (ids) => invoke<Impact>("impact_many", { ids }),
  changedOnDisk: () => invoke<string[]>("changed_on_disk"),
  saveOverwriting: () => invoke<ChangeEvent>("save_overwriting"),
  getSetting: (key) => invoke<unknown>("get_setting", { key }),
  setSetting: (key, value) => invoke<void>("set_setting", { key, value }),
  onChange: (fn) => listen<ChangeEvent>(PROJECT_CHANGED, (e) => fn(e.payload)),
};

// ---- terminal (#52); event names match shell.rs ----------------------------
export const TERMINAL_OUTPUT = "terminal-output";
export const TERMINAL_EXIT = "terminal-exit";
export const FILES_CHANGED = "files-changed";

export const terminalApi: TerminalApi & {
  onOutput(fn: (ev: TerminalOutput) => void): Promise<UnlistenFn>;
  onExit(fn: (ev: TerminalExit) => void): Promise<UnlistenFn>;
  onFilesChanged(fn: (ev: DiskChange) => void): Promise<UnlistenFn>;
} = {
  open: (rows, cols) => invoke<TerminalInfo>("open_terminal", { rows, cols }),
  write: (id, data) => invoke<void>("terminal_write", { id, data }),
  resize: (id, rows, cols) => invoke<void>("terminal_resize", { id, rows, cols }),
  close: (id) => invoke<void>("terminal_close", { id }),
  presets: () => invoke<TerminalPreset[]>("terminal_presets"),
  savePreset: (preset) => invoke<void>("save_terminal_preset", { preset }),
  deletePreset: (name) => invoke<void>("delete_terminal_preset", { name }),
  onOutput: (fn) => listen<TerminalOutput>(TERMINAL_OUTPUT, (e) => fn(e.payload)),
  onExit: (fn) => listen<TerminalExit>(TERMINAL_EXIT, (e) => fn(e.payload)),
  onFilesChanged: (fn) => listen<DiskChange>(FILES_CHANGED, (e) => fn(e.payload)),
};
