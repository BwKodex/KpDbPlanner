// The inspector: forms for everything editable on the selected Object or
// Group. The panel never edits what it shows. Each input sends an
// `EditRequest` to the command layer; the core replies with a change event,
// the model refetches the `Inspector`, and `show` renders it again. A
// refused edit shows its reason and puts back what the Project still has.
import type { ChangeEvent } from "../generated/ChangeEvent";
import type { CommandError } from "../generated/CommandError";
import type { EditRequest } from "../generated/EditRequest";
import type { Impact } from "../generated/Impact";
import type { Inspector } from "../generated/Inspector";
import { button, colourPicker, h, labelled, select, textInput, valueOf } from "./dom";
import { commentEditor } from "../markdown/commentEditor";
import { confirmDialog } from "./dialog";
import { tableSections, type InspectorContext, type SectionCtx } from "./table";

export type { InspectorContext } from "./table";

export interface InspectorApi {
  edit(request: EditRequest): Promise<ChangeEvent>;
  impact(id: string): Promise<Impact>;
}

export interface InspectorOptions {
  context: () => InspectorContext;
  /** Also tell the user in the app's message bar. */
  report: (message: string) => void;
}

/** A refusal as one readable line: `KP0110: reason; ...`. */
export function describeError(e: unknown): string {
  const err = e as CommandError | undefined;
  if (err?.diagnostics?.length) return err.diagnostics.map((d) => `${d.code}: ${d.message}`).join("; ");
  return e instanceof Error ? e.message : String(e);
}

export class InspectorPanel {
  private current: Inspector | null = null;
  private error: string | null = null;

  constructor(
    private root: HTMLElement,
    private api: InspectorApi,
    private opts: InspectorOptions,
  ) {}

  show(insp: Inspector | null): void {
    const focused = this.focusedKey();
    this.current = insp;
    this.root.replaceChildren();
    if (!insp) return;
    if (this.error) this.root.append(h("div", { class: "inspector-error", role: "alert" }, this.error));
    this.root.append(...this.render(insp));
    if (focused) this.restoreFocus(focused);
  }

  /** Clear any shown refusal (a new selection starts clean). */
  clearError(): void {
    this.error = null;
  }

  private focusedKey(): { key: string; start: number | null; end: number | null } | null {
    const a = document.activeElement as HTMLInputElement | null;
    if (!a || !this.root.contains(a) || !a.dataset?.key) return null;
    return { key: a.dataset.key, start: a.selectionStart ?? null, end: a.selectionEnd ?? null };
  }

  private restoreFocus(f: { key: string; start: number | null; end: number | null }): void {
    const el = [...this.root.querySelectorAll<HTMLInputElement>("[data-key]")].find((e) => e.dataset.key === f.key);
    if (!el) return;
    el.focus();
    try {
      if (f.start !== null && f.end !== null) el.setSelectionRange(f.start, f.end);
    } catch {
      /* not a text input */
    }
  }

  private async commit(req: EditRequest): Promise<void> {
    try {
      await this.api.edit(req);
      if (this.error) {
        this.error = null;
        this.root.querySelector(".inspector-error")?.remove();
      }
    } catch (e) {
      this.error = describeError(e);
      this.opts.report(this.error);
      this.show(this.current); // put back what the Project still has
    }
  }

  private render(insp: Inspector): Node[] {
    const commit = (req: EditRequest) => void this.commit(req);
    const ctx: SectionCtx = { insp, context: this.opts.context(), commit };
    const isGroup = insp.kind === "group";
    const edit = (key: string, value: string | null) =>
      commit(
        isGroup
          ? { type: "edit_group", id: insp.id, attrs: [{ key, value }] }
          : { type: "edit_object", id: insp.id, attrs: [{ key, value }] },
      );
    const out: Node[] = [
      h("h2", {}, insp.display_name),
      h("div", { class: "muted" }, `${insp.kind} · ${insp.id}`),
      labelled("Display name", textInput("display_name", insp.display_name, (v) => edit("display_name", v))),
    ];
    if (!isGroup) out.push(labelled("Db name", textInput("db_name", insp.db_name, (v) => edit("db_name", v))));
    out.push(labelled("Comment (Markdown)", commentEditor("comment", insp.comment, (v) => edit("comment", v))));
    const textColour = labelled(
      "Text colour (in this Layout; empty: automatic)",
      colourPicker("text_color", insp.text_color, (v) => commit({ type: "set_layout_text_color", id: insp.id, color: v })),
    );
    if (isGroup) {
      out.push(labelled("Colour", colourPicker("color", insp.color, (v) => edit("color", v))), textColour);
    } else {
      // an Object's colour belongs to the open Layout; with none it takes the complement of its Group's
      out.push(
        labelled(
          "Colour (in this Layout)",
          colourPicker("color", insp.color, (v) => commit({ type: "set_layout_color", id: insp.id, color: v })),
        ),
      );
      out.push(textColour);
      const groups = [{ value: "", label: "(Project root)" }, ...ctx.context.groups.map((g) => ({ value: g.id, label: g.label }))];
      out.push(
        labelled(
          "Group",
          select("group", insp.group ?? "", groups, (v) => commit({ type: "move_object", id: insp.id, to: v === "" ? null : v })),
        ),
      );
    }
    for (const a of insp.attrs) {
      out.push(labelled(a.label, textInput(`attr:${a.key}`, a.value, (v) => edit(a.key, v), a.multiline)));
    }
    if (insp.kind === "enum") out.push(this.enumValues(insp, commit));
    if (insp.table) out.push(tableSections(ctx));
    if (isGroup) out.push(this.groupAdders(insp, commit));
    out.push(button(isGroup ? "Delete group…" : "Delete…", "delete", () => void this.confirmDelete(insp), "danger"));
    return out;
  }

  private enumValues(insp: Inspector, commit: (r: EditRequest) => void): HTMLElement {
    const sec = h("section", { class: "enum-values" }, h("h3", {}, "Values"));
    for (const v of insp.enum_values) {
      const set = (value: string | null, display: string | null) =>
        commit({ type: "set_enum_value", enum_id: insp.id, key: v.key, value, display_name: display });
      sec.append(
        h(
          "div",
          { class: "constraint" },
          h("span", {}, v.key),
          textInput(`enum:${v.key}:value`, v.value, (x) => set(x, v.display_name)),
          textInput(`enum:${v.key}:display_name`, v.display_name, (x) => set(v.value, x)),
          button("Delete", `delete-enum:${v.key}`, () => commit({ type: "delete_enum_value", enum_id: insp.id, key: v.key }), "danger"),
        ),
      );
    }
    const add = h("div", { class: "add-form" }, textInput("add-enum:key", "", () => {}));
    (add.children[0] as HTMLInputElement).placeholder = "new value key";
    add.append(
      button("Add value", "add-enum", () =>
        commit({ type: "set_enum_value", enum_id: insp.id, key: valueOf(add, "add-enum:key"), value: null, display_name: null }),
      ),
    );
    sec.append(add);
    return sec;
  }

  private groupAdders(insp: Inspector, commit: (r: EditRequest) => void): HTMLElement {
    const table = h("div", { class: "add-form" }, textInput("add-table:name", "", () => {}));
    (table.children[0] as HTMLInputElement).placeholder = "new table db name";
    table.append(
      button("Add table", "add-table", () =>
        commit({ type: "add_table", group: insp.id, id: null, db_name: valueOf(table, "add-table:name") || null, display_name: null }),
      ),
    );
    const group = h("div", { class: "add-form" }, textInput("add-group:id", "", () => {}));
    (group.children[0] as HTMLInputElement).placeholder = "new sub-group id";
    group.append(
      button("Add group", "add-group", () =>
        commit({ type: "add_group", id: valueOf(group, "add-group:id"), parent: insp.id, display_name: null }),
      ),
    );
    return h("section", { class: "group-adders" }, h("h3", {}, `Contents (${insp.child_objects} objects, ${insp.child_groups} groups)`), table, group);
  }

  /** Show what a delete affects, and delete only after confirmation. */
  private async confirmDelete(insp: Inspector): Promise<void> {
    let impact: Impact;
    try {
      impact = await this.api.impact(insp.id);
    } catch (e) {
      this.error = describeError(e);
      this.opts.report(this.error);
      this.show(this.current);
      return;
    }
    const isGroup = insp.kind === "group";
    const body = h("div", { class: "impact" });
    if (impact.references.length === 0) {
      body.append(h("p", {}, "Nothing else refers to it."));
    } else {
      body.append(h("p", {}, "These refer to it:"));
      const ul = h("ul", {});
      for (const r of impact.references) {
        ul.append(h("li", {}, `${r.kind.replace(/_/g, " ")}: ${r.from}${r.removable ? "" : " (cannot be removed automatically)"}`));
      }
      body.append(ul, h("p", { class: "muted" }, "Confirming removes the references that can be removed."));
    }
    let deleteContents: HTMLInputElement | null = null;
    if (isGroup) {
      body.append(h("p", {}, `It holds ${impact.contained_objects} objects. By default they move to the parent group.`));
      deleteContents = h("input", { type: "checkbox", "data-key": "delete-contents" });
      body.append(h("label", {}, deleteContents, " Delete the contents too"));
    }
    const yes = await confirmDialog({
      title: `Delete ${insp.display_name}?`,
      body,
      confirmLabel: "Delete",
    });
    if (!yes) return;
    const removable = impact.references.some((r) => r.removable);
    if (isGroup) {
      const del = deleteContents?.checked ?? false;
      await this.commit({ type: "delete_group", id: insp.id, delete_contents: del, remove_references: del && removable });
    } else {
      await this.commit({ type: "delete_object", id: insp.id, remove_references: removable });
    }
  }
}
