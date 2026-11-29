// Connects the canvas gestures to the commands and dialogs: the one place
// `main.ts` has to call. Everything here is a command to the core or a
// dialog that ends in one (ADR 0005).
import type { ChangeEvent } from "../../generated/ChangeEvent";
import type { EditRequest } from "../../generated/EditRequest";
import type { Scene } from "../../generated/Scene";
import { deleteSelection, type DeleteApi } from "./deletion";
import { foreignKeyDrop, type ForeignKeyApi } from "./foreignKey";
import type { GestureApi, GestureHooks } from "./hooks";

export interface WireDeps {
  api: GestureApi & DeleteApi & ForeignKeyApi & { edit(request: EditRequest): Promise<ChangeEvent> };
  scene: () => Scene | null;
  /** Every Id in use (Groups and Objects), to propose a free Group Id. */
  takenIds: () => Set<string>;
  /** Await a command, showing a refusal instead of throwing. */
  run: (p: Promise<unknown>) => Promise<void>;
  say: (text: string, isError?: boolean) => void;
}

export function createGestureHooks(d: WireDeps): GestureHooks {
  const edit = (request: EditRequest) => void d.run(d.api.edit(request));
  return {
    api: d.api,
    say: d.say,
    newGroupId() {
      const taken = d.takenIds();
      let n = 1;
      while (taken.has(n === 1 ? "group" : `group_${n}`)) n++;
      return n === 1 ? "group" : `group_${n}`;
    },
    foreignKey: (source, target) => void d.run(foreignKeyDrop(d.api, source, target)),
    bulk: {
      moveTo: (ids, to) => edit({ type: "bulk_move_objects", ids, to }),
      setProperty: (ids, key, value) =>
        edit({ type: "bulk_edit_objects", ids, attrs: [{ key, value }] }),
      remove(ids) {
        const nodes = d.scene()?.nodes ?? [];
        const doomed = ids.map((id) => ({ id, kind: nodes.find((n) => n.id === id)?.kind ?? "table" }));
        void d.run(deleteSelection(d.api, doomed));
      },
    },
  };
}
