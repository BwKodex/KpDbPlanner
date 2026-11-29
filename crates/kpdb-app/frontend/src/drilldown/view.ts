// The drill-down view (#34): one Group's children as a list, with
// breadcrumbs back up. It holds no model and no positions (ADR 0005): the
// core says what is in a Group and in which order, and every edit goes
// through the same inspector and commands as on the canvas.
import { h } from "../inspector/dom";
import type { DrillDown } from "../generated/DrillDown";

export interface DrillApi {
  drillDown(group: string | null): Promise<DrillDown>;
}

export interface DrillDeps {
  api: DrillApi;
  /** A row was clicked (Groups too, as on the canvas). */
  onSelect(id: string): void;
  /** Await a command, showing a refusal instead of throwing. */
  run(p: Promise<unknown>): Promise<void>;
}

const ICON: Record<string, string> = { group: "▣", table: "▦", view: "◫", procedure: "ƒ", trigger: "⚡", sequence: "#", enum: "≡" };

export class DrillView {
  private current: string | null = null;
  private selected: string | null = null;
  private page: DrillDown | null = null;
  private seq = 0;

  constructor(
    private el: HTMLElement,
    private deps: DrillDeps,
  ) {
    el.classList.add("drill");
  }

  /** The Group being shown (`null`: the Project root). */
  get group(): string | null {
    return this.current;
  }

  /** Show a Group. A Group that no longer exists falls back to the root. */
  async show(group: string | null): Promise<void> {
    const seq = ++this.seq;
    let page: DrillDown;
    try {
      page = await this.deps.api.drillDown(group);
    } catch (e) {
      if (group === null) throw e;
      page = await this.deps.api.drillDown(null);
    }
    if (seq !== this.seq) return; // a newer navigation won
    this.page = page;
    this.current = page.group;
    this.render();
  }

  /** Reload the shown Group (after a change event). */
  refresh(): Promise<void> {
    return this.show(this.current);
  }

  setSelected(id: string | null) {
    this.selected = id;
    for (const li of this.el.querySelectorAll<HTMLElement>("li[data-id]")) {
      li.classList.toggle("selected", li.dataset.id === id);
    }
  }

  private go(group: string | null) {
    void this.deps.run(this.show(group));
  }

  private render() {
    const page = this.page;
    if (!page) return;
    const trail = h("nav", { class: "crumbs", "aria-label": "Breadcrumbs" });
    const crumb = (label: string, group: string | null, last: boolean) => {
      const b = h("button", { type: "button", class: "crumb" }, label);
      if (last) b.setAttribute("aria-current", "location");
      b.addEventListener("click", () => this.go(group));
      return b;
    };
    trail.append(crumb("Project", null, page.crumbs.length === 0));
    page.crumbs.forEach((c, i) => {
      trail.append(h("span", { class: "sep" }, "›"), crumb(c.label, c.id, i === page.crumbs.length - 1));
    });
    const list = h("ul", { class: "drill-list" });
    for (const item of page.items) {
      const li = h("li", { "data-id": item.id, "data-kind": item.kind, tabindex: "0" });
      li.classList.toggle("selected", item.id === this.selected);
      li.append(
        h("span", { class: "icon", "aria-hidden": "true" }, ICON[item.kind] ?? "•"),
        h("span", { class: "label" }, item.label),
        h("span", { class: "meta" }, item.count == null ? item.kind : `${item.count} object${item.count === 1 ? "" : "s"}`),
      );
      if (item.kind === "group") {
        const enter = h("button", { type: "button", class: "enter", title: "Open this Group" }, "›");
        enter.addEventListener("click", (e) => {
          e.stopPropagation();
          this.go(item.id);
        });
        li.append(enter);
        li.addEventListener("dblclick", () => this.go(item.id));
      }
      li.addEventListener("click", () => {
        this.setSelected(item.id);
        this.deps.onSelect(item.id);
      });
      li.addEventListener("keydown", (e) => {
        if (e.key === "Enter" && item.kind === "group") this.go(item.id);
        else if (e.key === " " || e.key === "Enter") li.click();
      });
      list.append(li);
    }
    if (page.items.length === 0) list.append(h("li", { class: "empty" }, "Nothing in this Group."));
    this.el.replaceChildren(trail, list);
  }
}
