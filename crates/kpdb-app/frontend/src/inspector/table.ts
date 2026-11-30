// The Table sections of the inspector: Fields, primary key, unique
// constraints, indexes, checks and foreign keys. Every control sends an
// `EditRequest`; nothing here changes what is shown (the core does, and the
// panel is re-rendered from the Inspector it sends back).
import type { EditRequest } from "../generated/EditRequest";
import type { FieldInspector } from "../generated/FieldInspector";
import type { Inspector } from "../generated/Inspector";
import type { TableInspector } from "../generated/TableInspector";
import { commentEditor } from "../markdown/commentEditor";
import { button, checkbox, checkedOf, h, labelled, numberInput, select, splitList, textInput, valueOf } from "./dom";

export interface InspectorContext {
  /** Ids of every Table, for foreign-key targets. */
  tables: string[];
  /** Every Group, flattened, for the Group selector. */
  groups: { id: string; label: string }[];
}

export interface SectionCtx {
  insp: Inspector;
  context: InspectorContext;
  commit: (req: EditRequest) => void;
}

export const LOGICAL_TYPES = [
  "boolean", "integer", "decimal", "float", "string", "binary",
  "date", "time", "datetime", "uuid", "json", "enum",
].map((t) => ({ value: t, label: t }));

const ACTIONS = ["", "cascade", "restrict", "set_null", "set_default", "no_action"].map((a) => ({
  value: a,
  label: a === "" ? "(default)" : a,
}));

const opt = (v: string | null) => (v === null || v === "" ? null : v);

function fieldRow(c: SectionCtx, t: TableInspector, f: FieldInspector): HTMLElement {
  const key = (a: string) => `field:${f.id}:${a}`;
  const edit = (attr: string, value: string | null) =>
    c.commit({ type: "edit_field", table: c.insp.id, id: f.id, attrs: [{ key: attr, value }] });
  const bool = (label: string, attr: string, on: boolean) =>
    labelled(label, checkbox(key(attr), on, (v) => edit(attr, v ? "true" : "false")), "inline");
  const kindSelect = select(
    key("default_kind"),
    f.default_kind,
    ["none", "value", "expression", "sequence"].map((k) => ({ value: k, label: k })),
    () => defaultChanged(),
  );
  const defaultText = textInput(key("default_text"), f.default_text, () => defaultChanged());
  // A default is one of three kinds; picking "none" removes it, and picking a
  // kind without text waits for the text.
  function defaultChanged() {
    const kind = (kindSelect as HTMLSelectElement).value;
    const text = (defaultText as HTMLInputElement).value.trim();
    if (kind === "none") {
      if (f.default_kind !== "none") edit("default_value", null);
    } else if (text !== "") {
      edit(`default_${kind}`, text);
    }
  }
  const pk = checkbox(key("primary_key"), f.primary_key, (on) => {
    const fields = on ? [...t.primary_key.filter((x) => x !== f.id), f.id] : t.primary_key.filter((x) => x !== f.id);
    c.commit({ type: "set_primary_key", table: c.insp.id, fields });
  });
  const summary = h("summary", {}, `${f.primary_key ? "🔑 " : ""}${f.id}`, h("span", { class: "muted" }, ` ${f.ty}${f.nullable ? "?" : ""}`));
  return h(
    "details",
    { class: "field" },
    summary,
    labelled("Type", select(key("ty"), f.ty, LOGICAL_TYPES, (v) => edit("type", v))),
    labelled("Primary key", pk, "inline"),
    bool("Nullable", "nullable", f.nullable),
    bool("Identity", "identity", f.identity),
    labelled("Length", numberInput(key("length"), f.length, (v) => edit("length", v))),
    labelled("Bits", numberInput(key("bits"), f.bits, (v) => edit("bits", v))),
    labelled("Precision", numberInput(key("precision"), f.precision, (v) => edit("precision", v))),
    labelled("Scale", numberInput(key("scale"), f.scale, (v) => edit("scale", v))),
    bool("Unsigned", "unsigned", f.unsigned === true),
    bool("Timezone", "timezone", f.timezone === true),
    labelled("Enum", textInput(key("enum_ref"), f.enum_ref, (v) => edit("enum", v))),
    labelled("Default", h("span", { class: "pair" }, kindSelect, defaultText)),
    labelled("Db name", textInput(key("db_name"), f.db_name, (v) => edit("db_name", v))),
    labelled("Display name", textInput(key("display_name"), f.display_name, (v) => edit("display_name", v))),
    labelled("Comment (Markdown)", commentEditor(key("comment"), f.comment, (v) => edit("comment", v))),
    button("Delete field", `delete-field:${f.id}`, () => c.commit({ type: "delete_field", table: c.insp.id, id: f.id }), "danger"),
  );
}

function constraintList(
  c: SectionCtx,
  title: string,
  kind: "unique" | "index" | "check",
  rows: { id: string; text: string }[],
): HTMLElement {
  const sec = h("section", { class: `constraints ${kind}` }, h("h3", {}, title));
  for (const r of rows) {
    sec.append(
      h(
        "div",
        { class: "constraint" },
        h("span", {}, `${r.id} `, h("span", { class: "muted" }, r.text)),
        button("Delete", `delete-${kind}:${r.id}`, () => c.commit({ type: "delete_constraint", table: c.insp.id, kind, id: r.id }), "danger"),
      ),
    );
  }
  return sec;
}

function addUniqueOrIndex(c: SectionCtx, kind: "unique" | "index"): HTMLElement {
  const k = (a: string) => `add-${kind}:${a}`;
  const form = h(
    "div",
    { class: "add-form" },
    textInput(k("id"), "", () => {}),
    textInput(k("fields"), "", () => {}),
  );
  (form.children[0] as HTMLInputElement).placeholder = "id";
  (form.children[1] as HTMLInputElement).placeholder = "fields, comma separated";
  let uniqueBox: HTMLInputElement | null = null;
  if (kind === "index") {
    uniqueBox = checkbox(k("unique"), false, () => {});
    form.append(labelled("Unique", uniqueBox, "inline"));
  }
  form.append(
    button("Add", `add-${kind}`, () => {
      const id = valueOf(form, k("id"));
      const fields = splitList(valueOf(form, k("fields")));
      c.commit(
        kind === "unique"
          ? { type: "add_unique", table: c.insp.id, id, fields, db_name: null }
          : { type: "add_index", table: c.insp.id, id, fields, unique: checkedOf(form, k("unique")), db_name: null },
      );
    }),
  );
  return form;
}

function addCheck(c: SectionCtx): HTMLElement {
  const form = h("div", { class: "add-form" }, textInput("add-check:id", "", () => {}), textInput("add-check:expression", "", () => {}));
  (form.children[0] as HTMLInputElement).placeholder = "id";
  (form.children[1] as HTMLInputElement).placeholder = "expression";
  form.append(
    button("Add", "add-check", () =>
      c.commit({
        type: "add_check",
        table: c.insp.id,
        id: valueOf(form, "add-check:id"),
        expression: valueOf(form, "add-check:expression"),
        db_name: null,
      }),
    ),
  );
  return form;
}

function foreignKeys(c: SectionCtx, t: TableInspector): HTMLElement {
  const sec = h("section", { class: "foreign-keys" }, h("h3", {}, "Foreign keys"));
  for (const fk of t.foreign_keys) {
    const actions = (which: "on_delete" | "on_update") =>
      select(`fk:${fk.id}:${which}`, fk[which] ?? "", ACTIONS, (v) => {
        const next = { on_delete: fk.on_delete, on_update: fk.on_update, [which]: opt(v) };
        c.commit({ type: "edit_foreign_key", table: c.insp.id, id: fk.id, on_delete: next.on_delete, on_update: next.on_update });
      });
    sec.append(
      h(
        "div",
        { class: "constraint fk" },
        h("div", {}, `${fk.id}: (${fk.fields.join(", ")}) → ${fk.references}${fk.references_fields.length ? ` (${fk.references_fields.join(", ")})` : ""}`),
        labelled("On delete", actions("on_delete"), "inline"),
        labelled("On update", actions("on_update"), "inline"),
        button("Delete", `delete-fk:${fk.id}`, () => c.commit({ type: "delete_constraint", table: c.insp.id, kind: "foreign_key", id: fk.id }), "danger"),
      ),
    );
  }
  const k = (a: string) => `add-fk:${a}`;
  const form = h(
    "div",
    { class: "add-form" },
    textInput(k("id"), "", () => {}),
    textInput(k("fields"), "", () => {}),
    select(k("references"), c.context.tables[0] ?? "", c.context.tables.map((x) => ({ value: x, label: x })), () => {}),
    textInput(k("references_fields"), "", () => {}),
    select(k("on_delete"), "", ACTIONS, () => {}),
    select(k("on_update"), "", ACTIONS, () => {}),
    labelled("Create missing column", checkbox(k("create_missing"), false, () => {}), "inline"),
  );
  (form.children[0] as HTMLInputElement).placeholder = "id";
  (form.children[1] as HTMLInputElement).placeholder = "columns, comma separated";
  (form.children[3] as HTMLInputElement).placeholder = "target columns (default: its key)";
  form.append(
    button("Add foreign key", "add-fk", () =>
      c.commit({
        type: "add_foreign_key",
        table: c.insp.id,
        id: valueOf(form, k("id")),
        fields: splitList(valueOf(form, k("fields"))),
        references: valueOf(form, k("references")),
        references_fields: splitList(valueOf(form, k("references_fields"))),
        on_delete: opt(valueOf(form, k("on_delete"))),
        on_update: opt(valueOf(form, k("on_update"))),
        db_name: null,
        create_missing: checkedOf(form, k("create_missing")),
      }),
    ),
  );
  sec.append(form);
  return sec;
}

export function tableSections(c: SectionCtx): HTMLElement {
  const t = c.insp.table!;
  const root = h("div", { class: "table-sections" });
  const fields = h("section", { class: "fields" }, h("h3", {}, `Fields (${t.fields.length})`));
  t.fields.forEach((f) => fields.append(fieldRow(c, t, f)));
  const add = h(
    "div",
    { class: "add-form" },
    textInput("add-field:id", "", () => {}),
    select("add-field:ty", "string", LOGICAL_TYPES, () => {}),
  );
  (add.children[0] as HTMLInputElement).placeholder = "new field id";
  add.append(
    button("Add field", "add-field", () =>
      c.commit({ type: "add_field", table: c.insp.id, id: valueOf(add, "add-field:id"), ty: valueOf(add, "add-field:ty"), attrs: [] }),
    ),
  );
  fields.append(add);
  root.append(fields);
  root.append(
    constraintList(c, "Unique", "unique", t.unique.map((u) => ({ id: u.id, text: `(${u.fields.join(", ")})` }))),
    addUniqueOrIndex(c, "unique"),
    constraintList(c, "Indexes", "index", t.indexes.map((i) => ({ id: i.id, text: `(${i.fields.join(", ")})${i.unique ? " unique" : ""}` }))),
    addUniqueOrIndex(c, "index"),
    constraintList(c, "Checks", "check", t.checks.map((k) => ({ id: k.id, text: k.expression ?? "" }))),
    addCheck(c),
    foreignKeys(c, t),
  );
  return root;
}
