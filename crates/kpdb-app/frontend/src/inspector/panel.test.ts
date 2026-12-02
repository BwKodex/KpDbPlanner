// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import { InspectorPanel, type InspectorApi } from "./panel";
import type { EditRequest } from "../generated/EditRequest";
import type { FieldInspector } from "../generated/FieldInspector";
import type { Impact } from "../generated/Impact";
import type { Inspector } from "../generated/Inspector";

const field = (o: Partial<FieldInspector>): FieldInspector => ({
  id: "name",
  ty: "string",
  bits: null,
  unsigned: null,
  length: 80,
  precision: null,
  scale: null,
  timezone: null,
  enum_ref: null,
  nullable: false,
  identity: false,
  default_kind: "none",
  default_text: null,
  db_name: null,
  display_name: null,
  comment: null,
  primary_key: false,
  ...o,
});

const table = (o: Partial<Inspector> = {}): Inspector => ({
  id: "customer",
  kind: "table",
  group: "sales",
  db_name: "customer",
  display_name: "Customer",
  comment: null,
  color: null,
  attrs: [],
  table: {
    fields: [field({ id: "id", ty: "integer", length: null, primary_key: true }), field({})],
    primary_key: ["id"],
    unique: [],
    indexes: [{ id: "ix_name", fields: ["name"], unique: false, expression: null, db_name: null }],
    checks: [],
    foreign_keys: [],
  },
  enum_values: [],
  child_groups: 0,
  child_objects: 0,
  ...o,
});

const group = (): Inspector => ({
  id: "sales",
  kind: "group",
  group: null,
  db_name: null,
  display_name: "Sales",
  comment: null,
  color: null,
  attrs: [],
  table: null,
  enum_values: [],
  child_groups: 0,
  child_objects: 3,
});

let root: HTMLElement;
let sent: EditRequest[];
let api: InspectorApi;
let reported: string[];
let impact: Impact;

function setup(edit: InspectorApi["edit"] = async (r) => (sent.push(r), {} as never)) {
  document.body.innerHTML = "";
  root = document.createElement("div");
  document.body.append(root);
  api = { edit, impact: async () => impact };
  return new InspectorPanel(root, api, {
    context: () => ({ tables: ["customer", "order"], groups: [{ id: "sales", label: "Sales" }, { id: "billing", label: "Billing" }] }),
    report: (m) => reported.push(m),
  });
}

function type(el: HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement, value: string) {
  el.value = value;
  el.dispatchEvent(new Event("change", { bubbles: true }));
}
const q = <T extends HTMLElement>(sel: string) => root.querySelector(sel) as T;

beforeEach(() => {
  sent = [];
  reported = [];
  impact = { id: "customer", references: [], contained_objects: 0 };
});

describe("InspectorPanel: tables and fields", () => {
  it("edits a Table's display name, db name and comment through the command layer", () => {
    const p = setup();
    p.show(table());
    type(q("[data-key='display_name']"), "Client");
    type(q("[data-key='comment']"), "Who buys");
    type(q("[data-key='db_name']"), "");
    expect(sent).toEqual([
      { type: "edit_object", id: "customer", attrs: [{ key: "display_name", value: "Client" }] },
      { type: "edit_object", id: "customer", attrs: [{ key: "comment", value: "Who buys" }] },
      { type: "edit_object", id: "customer", attrs: [{ key: "db_name", value: null }] },
    ]);
  });

  it("previews a Table's comment as sanitised Markdown beside the editor", () => {
    const p = setup();
    p.show(table({ comment: "**Who** buys <script>alert(1)</script>" }));
    expect(q("[data-preview='comment'] strong").textContent).toBe("Who");
    expect(document.querySelector("#details script, .md-preview script")).toBeNull();
  });

  it("moves a Table to another Group from the group selector", () => {
    const p = setup();
    p.show(table());
    type(q("[data-key='group']"), "billing");
    expect(sent).toEqual([{ type: "move_object", id: "customer", to: "billing" }]);
  });

  it("edits every attribute of a Field", () => {
    const p = setup();
    p.show(table());
    const k = (a: string) => q<HTMLInputElement>(`[data-key='field:name:${a}']`);
    type(k("length"), "120");
    type(k("ty"), "decimal");
    k("nullable").checked = true;
    k("nullable").dispatchEvent(new Event("change", { bubbles: true }));
    type(k("default_kind"), "expression");
    type(k("default_text"), "now()");
    type(k("precision"), "");
    expect(sent.map((r) => (r as { attrs: unknown }).attrs)).toEqual([
      [{ key: "length", value: "120" }],
      [{ key: "type", value: "decimal" }],
      [{ key: "nullable", value: "true" }],
      [{ key: "default_expression", value: "now()" }],
      [{ key: "precision", value: null }],
    ]);
    expect(sent[0]).toMatchObject({ type: "edit_field", table: "customer", id: "name" });
  });

  it("toggles a Field in the primary key", () => {
    const p = setup();
    p.show(table());
    const pk = q<HTMLInputElement>("[data-key='field:name:primary_key']");
    pk.checked = true;
    pk.dispatchEvent(new Event("change", { bubbles: true }));
    expect(sent).toEqual([{ type: "set_primary_key", table: "customer", fields: ["id", "name"] }]);
  });

  it("adds a Field with an Id and a type", () => {
    const p = setup();
    p.show(table());
    type(q("[data-key='add-field:id']"), "email");
    type(q("[data-key='add-field:ty']"), "string");
    q<HTMLButtonElement>("[data-action='add-field']").click();
    expect(sent).toEqual([{ type: "add_field", table: "customer", id: "email", ty: "string", attrs: [] }]);
  });

  it("adds an index and a foreign key that creates the missing column", () => {
    const p = setup();
    p.show(table());
    type(q("[data-key='add-index:id']"), "ix2");
    type(q("[data-key='add-index:fields']"), "name, id");
    q<HTMLInputElement>("[data-key='add-index:unique']").checked = true;
    q<HTMLButtonElement>("[data-action='add-index']").click();
    type(q("[data-key='add-fk:id']"), "fk_boss");
    type(q("[data-key='add-fk:fields']"), "boss_id");
    type(q("[data-key='add-fk:references']"), "customer");
    type(q("[data-key='add-fk:on_delete']"), "cascade");
    q<HTMLInputElement>("[data-key='add-fk:create_missing']").checked = true;
    q<HTMLButtonElement>("[data-action='add-fk']").click();
    expect(sent[0]).toEqual({ type: "add_index", table: "customer", id: "ix2", fields: ["name", "id"], unique: true, db_name: null });
    expect(sent[1]).toMatchObject({
      type: "add_foreign_key",
      table: "customer",
      id: "fk_boss",
      fields: ["boss_id"],
      references: "customer",
      on_delete: "cascade",
      on_update: null,
      create_missing: true,
    });
  });

  it("deletes an index without asking", () => {
    const p = setup();
    p.show(table());
    q<HTMLButtonElement>("[data-action='delete-index:ix_name']").click();
    expect(sent).toEqual([{ type: "delete_constraint", table: "customer", kind: "index", id: "ix_name" }]);
  });
});

describe("InspectorPanel: rejected edits", () => {
  it("shows the reason, reports it, and puts back the value the Project still has", async () => {
    const reason = { diagnostics: [{ severity: "error", code: "KP0110", message: "`unsigned` does not apply to type `string`", file: null, line: null, id_path: null }] };
    const p = setup(async () => Promise.reject(reason));
    const shown = table();
    p.show(shown);
    const input = q<HTMLInputElement>("[data-key='field:name:length']");
    type(input, "999");
    await vi.waitFor(() => expect(q(".inspector-error").textContent).toContain("KP0110"));
    expect(q(".inspector-error").textContent).toContain("does not apply");
    expect(reported[0]).toContain("KP0110");
    expect(q<HTMLInputElement>("[data-key='field:name:length']").value).toBe("80");
  });

  it("clears the error after the next successful edit", async () => {
    let fail = true;
    const p = setup(async () => (fail ? Promise.reject({ diagnostics: [{ severity: "error", code: "KP1530", message: "nope" }] }) : ({} as never)));
    p.show(table());
    type(q("[data-key='display_name']"), "x");
    await vi.waitFor(() => expect(q(".inspector-error")).not.toBeNull());
    fail = false;
    type(q("[data-key='display_name']"), "y");
    await vi.waitFor(() => expect(q(".inspector-error")).toBeNull());
  });
});

describe("InspectorPanel: delete shows the impact and asks to confirm", () => {
  it("lists what refers to the Table and deletes with references only after confirmation", async () => {
    impact = { id: "customer", references: [{ kind: "foreign_key", from: "order.fk_customer", owner: "order", removable: true }], contained_objects: 0 };
    const p = setup();
    p.show(table());
    q<HTMLButtonElement>("[data-action='delete']").click();
    await vi.waitFor(() => expect(document.querySelector(".dialog")).not.toBeNull());
    const dialog = document.querySelector(".dialog")!;
    expect(dialog.textContent).toContain("order.fk_customer");
    expect(sent).toEqual([]); // nothing happens before the confirmation
    dialog.querySelector<HTMLButtonElement>("[data-action='confirm']")!.click();
    await vi.waitFor(() => expect(sent).toEqual([{ type: "delete_object", id: "customer", remove_references: true }]));
    expect(document.querySelector(".dialog")).toBeNull();
  });

  it("changes nothing when cancelled", async () => {
    const p = setup();
    p.show(table());
    q<HTMLButtonElement>("[data-action='delete']").click();
    await vi.waitFor(() => expect(document.querySelector(".dialog")).not.toBeNull());
    document.querySelector<HTMLButtonElement>("[data-action='cancel']")!.click();
    await vi.waitFor(() => expect(document.querySelector(".dialog")).toBeNull());
    expect(sent).toEqual([]);
  });

  it("a Group delete moves its contents up unless told to delete them", async () => {
    impact = { id: "sales", references: [], contained_objects: 3 };
    const p = setup();
    p.show(group());
    q<HTMLButtonElement>("[data-action='delete']").click();
    await vi.waitFor(() => expect(document.querySelector(".dialog")).not.toBeNull());
    expect(document.querySelector(".dialog")!.textContent).toContain("3");
    document.querySelector<HTMLButtonElement>("[data-action='confirm']")!.click();
    await vi.waitFor(() => expect(sent).toEqual([{ type: "delete_group", id: "sales", delete_contents: false, remove_references: false }]));
  });
});

describe("InspectorPanel: groups and other Objects", () => {
  it("edits a Group's colour and name", () => {
    const p = setup();
    p.show(group());
    type(q("[data-key='color']"), "blue");
    type(q("[data-key='display_name']"), "Revenue");
    expect(sent).toEqual([
      { type: "edit_group", id: "sales", attrs: [{ key: "color", value: "blue" }] },
      { type: "edit_group", id: "sales", attrs: [{ key: "display_name", value: "Revenue" }] },
    ]);
  });

  it("offers preset colours for a Group; a click sets it and marks it", () => {
    const p = setup();
    p.show(group());
    const swatches = [...document.querySelectorAll<HTMLButtonElement>("[data-swatch]")];
    expect(swatches.length).toBeGreaterThanOrEqual(8);
    swatches[1].click();
    expect(sent).toEqual([
      { type: "edit_group", id: "sales", attrs: [{ key: "color", value: swatches[1].dataset.swatch }] },
    ]);
    expect(q<HTMLInputElement>("[data-key='color']").value).toBe(swatches[1].dataset.swatch);
    expect(swatches[1].classList.contains("on")).toBe(true);
  });

  it("sets a Table's colour in the open Layout", () => {
    const p = setup();
    p.show(table());
    q<HTMLButtonElement>("[data-swatch='#2f7dff']").click();
    expect(sent).toEqual([{ type: "set_layout_color", id: "customer", color: "#2f7dff" }]);
  });

  it("clears a Group's colour with the none swatch", () => {
    const p = setup();
    p.show({ ...group(), color: "#f5860a" });
    expect(document.querySelector("[data-swatch='#f5860a']")?.classList.contains("on")).toBe(true);
    q<HTMLButtonElement>("[data-swatch='']").click();
    expect(sent).toEqual([{ type: "edit_group", id: "sales", attrs: [{ key: "color", value: null }] }]);
  });

  it("adds a Table and a sub-Group inside a Group", () => {
    const p = setup();
    p.show(group());
    type(q("[data-key='add-table:name']"), "Invoice");
    q<HTMLButtonElement>("[data-action='add-table']").click();
    type(q("[data-key='add-group:id']"), "billing");
    q<HTMLButtonElement>("[data-action='add-group']").click();
    expect(sent).toEqual([
      { type: "add_table", group: "sales", id: null, db_name: "Invoice", display_name: null },
      { type: "add_group", id: "billing", parent: "sales", display_name: null },
    ]);
  });

  it("edits kind-specific attributes and enum values", () => {
    const p = setup();
    p.show({
      ...group(),
      id: "recent",
      kind: "view",
      db_name: "recent",
      attrs: [{ key: "definition", label: "Definition", value: "select 1", multiline: true }],
    });
    type(q("textarea[data-key='attr:definition']"), "select 2");
    expect(sent).toEqual([{ type: "edit_object", id: "recent", attrs: [{ key: "definition", value: "select 2" }] }]);
    sent = [];
    p.show({ ...group(), id: "status", kind: "enum", db_name: "status", enum_values: [{ key: "open", value: "open", display_name: null }] });
    type(q("[data-key='enum:open:value']"), "O");
    expect(sent).toEqual([{ type: "set_enum_value", enum_id: "status", key: "open", value: "O", display_name: null }]);
  });
});

describe("InspectorPanel: rendering", () => {
  it("keeps keyboard focus in the same input across a re-render", () => {
    const p = setup();
    p.show(table());
    q<HTMLInputElement>("[data-key='field:name:comment']").focus();
    p.show(table({ display_name: "Changed elsewhere" }));
    expect((document.activeElement as HTMLElement).dataset.key).toBe("field:name:comment");
  });

  it("shows nothing for no selection and escapes names", () => {
    const p = setup();
    p.show(null);
    expect(root.textContent).toBe("");
    p.show(table({ display_name: `<img src=x onerror=1>` }));
    expect(root.querySelector("img")).toBeNull();
  });
});
