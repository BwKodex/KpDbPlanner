// The Tauri IPC calls of import and sync (#48); handlers are in
// `src/shell_plans.rs`. Kept apart from `api.ts` so tickets running in
// parallel do not collide.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { ApplyResult } from "../generated/ApplyResult";
import type { ChangeEvent } from "../generated/ChangeEvent";
import type { CodeRunWarning } from "../generated/CodeRunWarning";
import type { ConnectionDto } from "../generated/ConnectionDto";
import type { ConnectionInput } from "../generated/ConnectionInput";
import type { JobEvent } from "../generated/JobEvent";
import type { JobStatus } from "../generated/JobStatus";
import type { ManifestSections } from "../generated/ManifestSections";
import type { PlanDecision } from "../generated/PlanDecision";
import type { PlanRequest } from "../generated/PlanRequest";
import type { PlanSelection } from "../generated/PlanSelection";
import type { PlanView } from "../generated/PlanView";
import type { RestorePointDto } from "../generated/RestorePointDto";
import type { SourceInput } from "../generated/SourceInput";
import type { ConnectionsApi } from "../connections/panel";
import type { SectionsApi } from "../connections/sections";
import type { PlansApi } from "./flow";

/** Event name; must match `PLAN_PROGRESS` in shell_plans.rs. */
export const PLAN_PROGRESS = "plan-progress";

export const plansApi: PlansApi & { restorePoints(): Promise<RestorePointDto[]> } = {
  planStart: (request: PlanRequest) => invoke<number>("plan_start", { request }),
  jobCancel: (job) => invoke<void>("job_cancel", { job }),
  jobStatus: (job) => invoke<JobStatus>("job_status", { job }),
  planView: () => invoke<PlanView>("plan_view"),
  planDecide: (decision: PlanDecision) => invoke<PlanView>("plan_decide", { decision }),
  planApply: (selection: PlanSelection) => invoke<ApplyResult>("plan_apply", { selection }),
  runCodeWarning: (kind) => invoke<CodeRunWarning>("run_code_warning", { kind }),
  onProgress: (fn) => listen<JobEvent>(PLAN_PROGRESS, (e) => fn(e.payload)),
  restorePoints: () => invoke<RestorePointDto[]>("restore_points"),
};

export const connectionsApi: ConnectionsApi & { names(): Promise<string[]> } = {
  list: () => invoke<ConnectionDto[]>("connections_list"),
  save: (input: ConnectionInput) => invoke<ConnectionDto>("connection_save", { input }),
  remove: (name) => invoke<void>("connection_delete", { name }),
  names: async () => (await invoke<ConnectionDto[]>("connections_list")).map((c) => c.name),
};

export const sectionsApi: SectionsApi = {
  sections: () => invoke<ManifestSections>("manifest_sections"),
  setSource: (source: SourceInput) => invoke<ChangeEvent>("set_source", { source }),
  removeSource: (name) => invoke<ChangeEvent>("remove_source", { name }),
  setTarget: (name, toml) => invoke<ChangeEvent>("set_target", { name, toml }),
  removeTarget: (name) => invoke<ChangeEvent>("remove_target", { name }),
  connectionNames: connectionsApi.names,
};
