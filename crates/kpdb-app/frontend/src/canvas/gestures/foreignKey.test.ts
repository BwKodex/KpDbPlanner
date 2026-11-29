// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ChangeEvent } from "../../generated/ChangeEvent";
import type { Inspector } from "../../generated/Inspector";
import { foreignKeyDrop, type ForeignKeyApi } from "./foreignKey";

const table = (id: string, pk: string[], fks: string[] = []): Inspector =>
  ({
    id,
    kind: "table",
    group: null,
    db_name: id,
    display_name: id,
    comment: null,
    color: null,
    attrs: [],
    enum_values: [],
    child_groups: 0,
    child_objects: 0,
    table: {
      fields: [],
      primary_key: pk,
      unique: [],
      indexes: [],
      checks: [],
      foreign_keys: fks.map((id) => ({
        id,
        fields: [],
        references: "x",
        references_fields: [],
        on_delete: null,
        on_update: null,
        db_name: null,
      })),
    },
  }) as Inspector;

const click = (action: string) =>
  (document.querySelector(`[data-action='${action}']`) as HTMLButtonElement).click();
const input = (key: string) => document.querySelector(`[data-key='${key}']`) as HTMLInputElement;
const tick = () => new Promise((r) => setTimeout(r, 0));

let api: ForeignKeyApi & { edit: ReturnType<typeof vi.fn> };
beforeEach(() => {
  document.body.replaceChildren();
  api = {
    inspector: vi.fn(async (id: string) =>
      id === "order" ? table("order", ["id"], ["fk_order_customer_id"]) : table("customer", ["id"]),
    ),
    edit: vi.fn(async () => ({}) as ChangeEvent),
  };
});

describe("dropping a Field on another Table", () => {
  it("opens the dialog prefilled with the Field, the target and its key, then adds the foreign key", async () => {
    const done = foreignKeyDrop(api, { table: "order", field: "customer_id" }, { table: "customer", field: null });
    await tick();
    expect(document.querySelector(".dialog")).not.toBeNull();
    expect(input("fk:fields").value).toBe("customer_id");
    expect(input("fk:references").value).toBe("customer");
    expect(input("fk:references_fields").value).toBe("id");
    // the id is made unique against the Table's existing foreign keys
    expect(input("fk:id").value).toBe("fk_order_customer_id_2");
    (document.querySelector("[data-key='fk:on_delete']") as HTMLSelectElement).value = "cascade";
    click("confirm");
    await done;
    expect(api.edit).toHaveBeenCalledWith({
      type: "add_foreign_key",
      table: "order",
      id: "fk_order_customer_id_2",
      fields: ["customer_id"],
      references: "customer",
      references_fields: ["id"],
      on_delete: "cascade",
      on_update: null,
      db_name: null,
      create_missing: false,
    });
  });

  it("uses the Field the drop landed on as the target column", async () => {
    const done = foreignKeyDrop(api, { table: "order", field: "customer_id" }, { table: "customer", field: "code" });
    await tick();
    expect(input("fk:references_fields").value).toBe("code");
    click("cancel");
    await done;
  });

  it("changes nothing when cancelled", async () => {
    const done = foreignKeyDrop(api, { table: "order", field: "customer_id" }, { table: "customer", field: null });
    await tick();
    click("cancel");
    await done;
    expect(api.edit).not.toHaveBeenCalled();
  });

  it("leaves the target columns empty when the target has no single-column key, and lets the core say why", async () => {
    api.inspector = vi.fn(async (id: string) => (id === "order" ? table("order", []) : table("customer", ["a", "b"])));
    const done = foreignKeyDrop(api, { table: "order", field: "customer_id" }, { table: "customer", field: null });
    await tick();
    expect(input("fk:references_fields").value).toBe("");
    click("cancel");
    await done;
  });

  it("rejects with the core's reason when the edit is refused", async () => {
    api.edit = vi.fn(async () => {
      throw { diagnostics: [{ code: "KP0700", message: "type mismatch" }] };
    });
    const done = foreignKeyDrop(api, { table: "order", field: "customer_id" }, { table: "customer", field: null });
    await tick();
    click("confirm");
    await expect(done).rejects.toMatchObject({ diagnostics: [{ code: "KP0700" }] });
  });
});
