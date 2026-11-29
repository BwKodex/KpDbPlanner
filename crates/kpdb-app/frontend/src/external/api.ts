// The IPC surface of external changes and recovery (#32); handlers are in
// `src/shell.rs`. Event names must match `FILES_CHANGED` and
// `WATCH_DEGRADED` there.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { DiskChange } from "../generated/DiskChange";
import type { RecoveryOffer } from "../generated/RecoveryOffer";
import type { RecoveryResult } from "../generated/RecoveryResult";
import type { WatchDegraded } from "../generated/WatchDegraded";
import type { ExternalApi } from "./panel";

export const FILES_CHANGED = "files-changed";
export const WATCH_DEGRADED = "watch-degraded";

export const externalApi: ExternalApi & {
  onFilesChanged(fn: (c: DiskChange) => void): Promise<UnlistenFn>;
  onWatchDegraded(fn: (d: WatchDegraded) => void): Promise<UnlistenFn>;
} = {
  resolveConflicts: (resolutions) => invoke<DiskChange>("resolve_conflicts", { resolutions }),
  checkDisk: () => invoke<DiskChange>("check_disk"),
  pendingRecovery: () => invoke<RecoveryOffer | null>("pending_recovery"),
  restoreRecovery: () => invoke<RecoveryResult>("restore_recovery"),
  discardRecovery: () => invoke<void>("discard_recovery"),
  onFilesChanged: (fn) => listen<DiskChange>(FILES_CHANGED, (e) => fn(e.payload)),
  onWatchDegraded: (fn) => listen<WatchDegraded>(WATCH_DEGRADED, (e) => fn(e.payload)),
};
