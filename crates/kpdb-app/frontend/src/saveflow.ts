// Saving: explicit save with a confirmation before overwriting files that
// changed on disk (the core refuses with KP1502 and writes nothing), and
// optional autosave. Whether to autosave is an app setting, not part of any
// Project (see `AppSettings` in the Rust crate).
import type { ChangeEvent } from "./generated/ChangeEvent";
import type { CommandError } from "./generated/CommandError";
import type { Status } from "./generated/Status";

export interface SaveApi {
  save(): Promise<ChangeEvent>;
  saveOverwriting(): Promise<ChangeEvent>;
  changedOnDisk(): Promise<string[]>;
}

/** The code of a save refused because files changed on disk. */
export const SAVE_CONFLICT = "KP1502";

function isConflict(e: unknown): boolean {
  return (e as CommandError | undefined)?.diagnostics?.[0]?.code === SAVE_CONFLICT;
}

/**
 * Save. When files changed on disk, `confirm` gets their names; only a yes
 * overwrites them. Other failures are passed on.
 */
export async function saveWithConfirmation(
  api: SaveApi,
  confirm: (changedFiles: string[]) => Promise<boolean>,
): Promise<"saved" | "overwritten" | "declined"> {
  try {
    await api.save();
    return "saved";
  } catch (e) {
    if (!isConflict(e)) throw e;
  }
  if (!(await confirm(await api.changedOnDisk()))) return "declined";
  await api.saveOverwriting();
  return "overwritten";
}

/**
 * Saves a while after the last change, when enabled. Feed it every status
 * the core reports. A failed save is reported once and not retried until
 * the next change, so a conflict never turns into a loop.
 */
export class Autosave {
  enabled = false;
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor(
    private save: () => Promise<unknown>,
    private delayMs = 1500,
    private onError: (e: unknown) => void = () => {},
  ) {}

  observe(status: Status | null): void {
    clearTimeout(this.timer);
    this.timer = undefined;
    if (!this.enabled || !status?.dirty) return;
    this.timer = setTimeout(() => {
      this.timer = undefined;
      this.save().catch(this.onError);
    }, this.delayMs);
  }
}
