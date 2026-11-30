// The bar that appears while two or more nodes are selected: hide, collapse,
// move to a Group, set one shared property, delete. Each button is one
// command, so one undo step. It decides nothing: the core accepts or refuses.
import type { SceneNode } from "../../generated/SceneNode";
import { button, h, select, textInput, valueOf } from "../../inspector/dom";
import type { BulkActions, GestureApi } from "./hooks";

export interface SelectionBarDeps {
  bulk: BulkActions;
  api: Pick<GestureApi, "setHidden" | "setCollapsedMany">;
  /** Await a command, showing a refusal instead of throwing. */
  run(p: Promise<unknown>): Promise<void>;
}

const PROPERTIES = [
  { value: "comment", label: "Comment" },
  { value: "display_name", label: "Display name" },
];

export class SelectionBar {
  private ids: string[] = [];
  private shown = "";

  constructor(
    private host: HTMLElement,
    private deps: SelectionBarDeps,
  ) {
    host.hidden = true;
  }

  /** Redraw for the current selection (call after every selection or scene change). */
  update(selection: SceneNode[], groups: { id: string; label: string }[]): void {
    const signature = JSON.stringify([selection.map((n) => [n.id, n.kind, n.collapsed]), groups]);
    if (signature === this.shown) return; // keep focus and typed text across redraws
    this.shown = signature;
    this.ids = selection.map((n) => n.id);
    this.host.hidden = selection.length < 2;
    if (selection.length < 2) {
      this.host.replaceChildren();
      return;
    }
    const objectsOnly = selection.every((n) => n.kind !== "group");
    const allCollapsed = selection.every((n) => n.collapsed);
    const keep = this.host.querySelector<HTMLInputElement>("[data-key='bulk-value']")?.value ?? "";
    const value = textInput("bulk-value", keep, () => {});
    (value as HTMLInputElement).placeholder = "value (empty removes)";
    const move = button("Move to", "bulk-move", () => this.deps.bulk.moveTo(this.ids, this.group() || null));
    const set = button("Set", "bulk-set", () => {
      const v = valueOf(this.host, "bulk-value");
      this.deps.bulk.setProperty(this.ids, valueOf(this.host, "bulk-property"), v === "" ? null : v);
    });
    move.disabled = !objectsOnly;
    set.disabled = !objectsOnly;
    const prevGroup = this.group();
    const groupSelect = select(
      "bulk-group",
      prevGroup,
      [{ value: "", label: "(project root)" }, ...groups.map((g) => ({ value: g.id, label: g.label }))],
      () => {},
    );
    this.host.replaceChildren(
      h("span", { class: "count" }, `${selection.length} selected`),
      button("Hide", "bulk-hide", () => void this.deps.run(this.deps.api.setHidden(this.ids, true))),
      button(allCollapsed ? "Expand" : "Collapse", "bulk-collapse", () =>
        void this.deps.run(this.deps.api.setCollapsedMany(this.ids, !allCollapsed)),
      ),
      groupSelect,
      move,
      select("bulk-property", "comment", PROPERTIES, () => {}),
      value,
      set,
      button("Delete", "bulk-delete", () => this.deps.bulk.remove(this.ids), "danger"),
    );
  }

  private group(): string {
    return this.host.querySelector<HTMLSelectElement>("[data-key='bulk-group']")?.value ?? "";
  }
}
