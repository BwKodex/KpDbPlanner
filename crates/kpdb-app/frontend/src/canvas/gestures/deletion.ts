// Delete from the canvas: show everything that refers to the selection
// (foreign keys, view dependencies, triggers, Layout entries...) and delete
// only after confirmation, as one undoable step. A Group offers to move its
// contents to the parent (the default) or delete them too.
import type { ChangeEvent } from "../../generated/ChangeEvent";
import type { EditRequest } from "../../generated/EditRequest";
import type { Impact } from "../../generated/Impact";
import { confirmDialog } from "../../inspector/dialog";
import { h } from "../../inspector/dom";

export interface DeleteApi {
  impact(id: string): Promise<Impact>;
  impactMany(ids: string[]): Promise<Impact>;
  edit(request: EditRequest): Promise<ChangeEvent>;
}

export interface Doomed {
  id: string;
  /** `group` or an Object kind. */
  kind: string;
}

function refused(message: string) {
  return { diagnostics: [{ severity: "error", code: "KP1672", message, file: null, line: null, id_path: null }] };
}

function references(impact: Impact): HTMLElement {
  const body = h("div", { class: "impact" });
  if (impact.references.length === 0) {
    body.append(h("p", {}, "Nothing else refers to it."));
    return body;
  }
  body.append(h("p", {}, "These refer to it:"));
  const ul = h("ul", {});
  for (const r of impact.references) {
    ul.append(h("li", {}, `${r.kind.replace(/_/g, " ")}: ${r.from}${r.removable ? "" : " (cannot be removed automatically)"}`));
  }
  body.append(ul, h("p", { class: "muted" }, "Confirming removes the references that can be removed."));
  return body;
}

/** Confirm, then delete. Resolves when done or cancelled; rejects with the core's refusal. */
export async function deleteSelection(api: DeleteApi, doomed: Doomed[]): Promise<void> {
  if (doomed.length === 0) throw refused("nothing is selected");
  const groups = doomed.filter((d) => d.kind === "group");
  if (groups.length > 0 && doomed.length > 1) {
    throw refused("a Group is deleted on its own: select the Group, or select only Objects");
  }
  if (groups.length === 1) {
    const g = groups[0];
    const impact = await api.impact(g.id);
    const body = references(impact);
    body.append(h("p", {}, `It holds ${impact.contained_objects} objects. By default they move to the parent group.`));
    const del = h("input", { type: "checkbox", "data-key": "delete-contents" });
    body.append(h("label", {}, del, " Delete the contents too"));
    const yes = await confirmDialog({ title: `Delete ${g.id}?`, body, confirmLabel: "Delete" });
    if (!yes) return;
    const removable = impact.references.some((r) => r.removable);
    await api.edit({
      type: "delete_group",
      id: g.id,
      delete_contents: del.checked,
      remove_references: del.checked && removable,
    });
    return;
  }
  const ids = doomed.map((d) => d.id);
  const impact = await api.impactMany(ids);
  const title = ids.length === 1 ? `Delete ${ids[0]}?` : `Delete ${ids.length} objects?`;
  const yes = await confirmDialog({ title, body: references(impact), confirmLabel: "Delete" });
  if (!yes) return;
  await api.edit({
    type: "bulk_delete_objects",
    ids,
    remove_references: impact.references.some((r) => r.removable),
  });
}
