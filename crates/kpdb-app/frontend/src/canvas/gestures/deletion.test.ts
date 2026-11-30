// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ChangeEvent } from "../../generated/ChangeEvent";
import type { Impact } from "../../generated/Impact";
import { deleteSelection, type DeleteApi } from "./deletion";

const click = (action: string) =>
  (document.querySelector(`[data-action='${action}']`) as HTMLButtonElement).click();
const tick = () => new Promise((r) => setTimeout(r, 0));
const dialogText = () => document.querySelector(".dialog")?.textContent ?? "";

const impact: Impact = {
  id: "customer, order",
  contained_objects: 0,
  references: [
    { kind: "foreign_key", from: "invoice.fk_customer", owner: "invoice", removable: true },
    { kind: "view_dependency", from: "recent", owner: "recent", removable: true },
    { kind: "trigger", from: "trg_audit", owner: "trg_audit", removable: false },
    { kind: "layout", from: "main", owner: "main", removable: true },
  ],
};

let api: DeleteApi & { edit: ReturnType<typeof vi.fn> };
beforeEach(() => {
  document.body.replaceChildren();
  api = {
    impact: vi.fn(async () => ({ ...impact, id: "billing", contained_objects: 4 })),
    impactMany: vi.fn(async () => impact),
    edit: vi.fn(async () => ({}) as ChangeEvent),
  };
});

describe("deleting a selection of Objects", () => {
  it("lists foreign keys, view dependencies, triggers and Layout entries before confirming", async () => {
    const done = deleteSelection(api, [
      { id: "customer", kind: "table" },
      { id: "order", kind: "table" },
    ]);
    await tick();
    const t = dialogText();
    expect(t).toContain("foreign key: invoice.fk_customer");
    expect(t).toContain("view dependency: recent");
    expect(t).toContain("trigger: trg_audit");
    expect(t).toContain("layout: main");
    expect(api.edit).not.toHaveBeenCalled();
    click("confirm");
    await done;
    expect(api.edit).toHaveBeenCalledWith({
      type: "bulk_delete_objects",
      ids: ["customer", "order"],
      remove_references: true,
    });
  });

  it("deletes nothing when cancelled", async () => {
    const done = deleteSelection(api, [{ id: "customer", kind: "table" }]);
    await tick();
    click("cancel");
    await done;
    expect(api.edit).not.toHaveBeenCalled();
  });

  it("says nothing refers to it when nothing does", async () => {
    api.impactMany = vi.fn(async () => ({ ...impact, references: [] }));
    const done = deleteSelection(api, [{ id: "customer", kind: "table" }]);
    await tick();
    expect(dialogText()).toContain("Nothing else refers to it");
    click("cancel");
    await done;
  });
});

describe("deleting a Group", () => {
  it("moves the contents to the parent Group by default", async () => {
    const done = deleteSelection(api, [{ id: "billing", kind: "group" }]);
    await tick();
    expect(dialogText()).toContain("4 objects");
    click("confirm");
    await done;
    expect(api.edit).toHaveBeenCalledWith({
      type: "delete_group",
      id: "billing",
      delete_contents: false,
      remove_references: false,
    });
  });

  it("deletes the contents too when asked", async () => {
    const done = deleteSelection(api, [{ id: "billing", kind: "group" }]);
    await tick();
    const box = document.querySelector("[data-key='delete-contents']") as HTMLInputElement;
    box.checked = true;
    click("confirm");
    await done;
    expect(api.edit).toHaveBeenCalledWith({
      type: "delete_group",
      id: "billing",
      delete_contents: true,
      remove_references: true,
    });
  });

  it("refuses a mixed selection with a reason, before asking anything", async () => {
    await expect(
      deleteSelection(api, [
        { id: "billing", kind: "group" },
        { id: "order", kind: "table" },
      ]),
    ).rejects.toMatchObject({ diagnostics: [{ code: "KP1672" }] });
    expect(document.querySelector(".dialog")).toBeNull();
  });
});
