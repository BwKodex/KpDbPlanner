// Dragging from a Field onto another Table opens this dialog, prefilled, and
// adds the foreign key through the command layer. The core decides whether
// it is valid: a refusal rejects with its diagnostics and nothing changes.
import type { ChangeEvent } from "../../generated/ChangeEvent";
import type { EditRequest } from "../../generated/EditRequest";
import type { Inspector } from "../../generated/Inspector";
import { confirmDialog } from "../../inspector/dialog";
import { checkbox, checkedOf, h, labelled, select, splitList, textInput, valueOf } from "../../inspector/dom";

export interface ForeignKeyApi {
  inspector(id: string): Promise<Inspector>;
  edit(request: EditRequest): Promise<ChangeEvent>;
}

export interface FieldRef {
  table: string;
  field: string;
}
export interface DropTarget {
  table: string;
  /** The Field row the pointer was released on, if any. */
  field: string | null;
}

const ACTIONS = ["", "cascade", "restrict", "set_null", "set_default", "no_action"].map((a) => ({
  value: a,
  label: a === "" ? "(default)" : a,
}));
const opt = (v: string) => (v === "" ? null : v);

function uniqueId(base: string, taken: string[]): string {
  let id = base;
  for (let n = 2; taken.includes(id); n++) id = `${base}_${n}`;
  return id;
}

/**
 * Ask for a foreign key from `source` to `target` and add it. Resolves when
 * done or cancelled; rejects with the core's refusal.
 */
export async function foreignKeyDrop(api: ForeignKeyApi, source: FieldRef, target: DropTarget): Promise<void> {
  const [from, to] = await Promise.all([api.inspector(source.table), api.inspector(target.table)]);
  const key = to.table?.primary_key ?? [];
  const targetFields = target.field ? [target.field] : key.length === 1 ? key : [];
  const id = uniqueId(
    `fk_${source.table}_${source.field}`,
    (from.table?.foreign_keys ?? []).map((f) => f.id),
  );
  const k = (a: string) => `fk:${a}`;
  const body = h(
    "div",
    { class: "fk-dialog" },
    h("p", {}, `${source.table}.${source.field} → ${target.table}`),
    labelled("Id", textInput(k("id"), id, () => {})),
    labelled("Columns", textInput(k("fields"), source.field, () => {})),
    labelled("References", textInput(k("references"), target.table, () => {})),
    labelled("Target columns", textInput(k("references_fields"), targetFields.join(", "), () => {})),
    labelled("On delete", select(k("on_delete"), "", ACTIONS, () => {}), "inline"),
    labelled("On update", select(k("on_update"), "", ACTIONS, () => {}), "inline"),
    labelled("Create missing column", checkbox(k("create_missing"), false, () => {}), "inline"),
  );
  const yes = await confirmDialog({ title: "Add foreign key", body, confirmLabel: "Add" });
  if (!yes) return;
  await api.edit({
    type: "add_foreign_key",
    table: source.table,
    id: valueOf(body, k("id")),
    fields: splitList(valueOf(body, k("fields"))),
    references: valueOf(body, k("references")),
    references_fields: splitList(valueOf(body, k("references_fields"))),
    on_delete: opt(valueOf(body, k("on_delete"))),
    on_update: opt(valueOf(body, k("on_update"))),
    db_name: null,
    create_missing: checkedOf(body, k("create_missing")),
  });
}
