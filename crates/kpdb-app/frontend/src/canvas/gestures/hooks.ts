// What the canvas needs from the editing side to support gestures. The
// canvas holds no model (ADR 0005): each hook is a command to the core or a
// dialog that ends in one. Optional on `CanvasDeps`, so a canvas without
// them is a read-and-arrange canvas.
import type { ChangeEvent } from "../../generated/ChangeEvent";
import type { NodeMove } from "../../generated/NodeMove";
import type { DropTarget, FieldRef } from "./foreignKey";

export interface GestureApi {
  moveNodes(moves: NodeMove[], drag: boolean): Promise<ChangeEvent>;
  dropIntoGroup(moves: NodeMove[], to: string | null): Promise<ChangeEvent>;
  addTableAt(group: string | null, x: number, y: number): Promise<ChangeEvent>;
  addGroupAt(id: string, parent: string | null, x: number, y: number): Promise<ChangeEvent>;
  setCollapsedMany(ids: string[], collapsed: boolean): Promise<ChangeEvent>;
  setHidden(ids: string[], hidden: boolean): Promise<ChangeEvent>;
}

/** What the selection bar does to the selected Objects and Groups. */
export interface BulkActions {
  /** Move Objects into a Group (`null`: the root). */
  moveTo(ids: string[], group: string | null): void;
  /** Set one Object attribute (`comment`, `display_name`) on all of them. */
  setProperty(ids: string[], key: string, value: string | null): void;
  /** Confirm and delete (see `deletion.ts`). */
  remove(ids: string[]): void;
}

export interface GestureHooks {
  api: GestureApi;
  bulk: BulkActions;
  /** A Field was dropped on a Table: open the foreign key dialog. */
  foreignKey(source: FieldRef, target: DropTarget): void;
  /** An unused Id for a new Group. */
  newGroupId(): string;
  /** Show a message (a refusal or a hint). */
  say(text: string, isError?: boolean): void;
}
