// The Tauri IPC surface. Every call goes to the Rust core; see
// `src/shell.rs` for the handlers and the README notes in the PR for the
// event names. Rejected commands reject with a `CommandError`.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { Api } from "./controller";
import type { ChangeEvent } from "./generated/ChangeEvent";
import type { DiagnosticDto } from "./generated/DiagnosticDto";
import type { ObjectDetails } from "./generated/ObjectDetails";
import type { ProjectSummary } from "./generated/ProjectSummary";
import type { Scene } from "./generated/Scene";
import type { ThemeName } from "./generated/ThemeName";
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
  startupPath(): Promise<string | null>;
  smokeReport(drawnNodes: number, theme: string): Promise<void>;
  diagnostics(): Promise<DiagnosticDto[]>;
  moveNode(id: string, x: number, y: number, drag: boolean): Promise<ChangeEvent>;
  setCollapsed(id: string, collapsed: boolean): Promise<ChangeEvent>;
  undo(): Promise<ChangeEvent>;
  redo(): Promise<ChangeEvent>;
  save(): Promise<ChangeEvent>;
  reload(): Promise<ChangeEvent>;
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
