// Applying `scene_update` replies (ADR 0010) to the scene the controller
// holds. The reference implementation is `SceneUpdate::apply_to` in
// `src/canvas_dto.rs`; `fixtures/sceneUpdates.json` (written by the Rust test
// `tests/scene_delta.rs`) checks that this file agrees with it.
import type { Scene } from "./generated/Scene";
import type { SceneUpdate } from "./generated/SceneUpdate";

export interface Held {
  scene: Scene;
  serial: number;
}

/** Node Id to index, shared by every scene with the same nodes in the same order. */
const indexes = new WeakMap<Scene, Map<string, number>>();

function indexOf(scene: Scene): Map<string, number> {
  let ix = indexes.get(scene);
  if (!ix) {
    ix = new Map(scene.nodes.map((n, i) => [n.id, i]));
    indexes.set(scene, ix);
  }
  return ix;
}

/**
 * The scene after `update`, or `null` when a delta does not apply to what is
 * held (a different scene, or a node it does not know): the caller then asks
 * again without a serial and gets a full scene. Never mutates `held`.
 */
export function applyUpdate(held: Held | null, update: SceneUpdate): Held | null {
  if (update.kind === "full") return { scene: update.scene, serial: update.serial };
  if (!held || held.serial !== update.base) return null;
  if (update.nodes.length === 0) return { scene: held.scene, serial: update.serial };
  const ix = indexOf(held.scene);
  const nodes = held.scene.nodes.slice();
  for (const n of update.nodes) {
    const i = ix.get(n.id);
    if (i === undefined) return null;
    nodes[i] = n;
  }
  const scene = { ...held.scene, nodes };
  indexes.set(scene, ix); // same Ids in the same order
  return { scene, serial: update.serial };
}
