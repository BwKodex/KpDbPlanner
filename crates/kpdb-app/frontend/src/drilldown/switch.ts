// Switching between the canvas and the drill-down (#34). The choice is an
// app setting per Project (the core stores it; no Project file changes), and
// the selection travels with the switch.
import type { ViewMode } from "../generated/ViewMode";

export interface SwitchApi {
  viewMode(): Promise<ViewMode>;
  setViewMode(mode: ViewMode): Promise<void>;
}

/** What the page does to show a view; the canvas keeps its own selection. */
export interface SwitchUi {
  showCanvas(): void;
  /** Show the drill-down on this Group (`null`: the root). */
  showDrill(group: string | null): void;
}

interface NodeRef {
  id: string;
  parent: string | null;
}

/** The Group the drill-down opens on: the one holding the selection, so the
 * selected row is listed (the root when nothing is selected). */
export function groupToShow(selection: string | null, nodes: NodeRef[]): string | null {
  if (selection === null) return null;
  return nodes.find((n) => n.id === selection)?.parent ?? null;
}

export class ViewSwitch {
  mode: ViewMode = "canvas";

  constructor(
    private api: SwitchApi,
    private ui: SwitchUi,
  ) {}

  /** Apply the remembered mode for the Project just opened. */
  async load(selection: string | null, nodes: NodeRef[] = []): Promise<void> {
    try {
      this.mode = await this.api.viewMode();
    } catch {
      this.mode = "canvas";
    }
    this.apply(selection, nodes);
  }

  async toggle(selection: string | null, nodes: NodeRef[]): Promise<void> {
    this.mode = this.mode === "canvas" ? "drilldown" : "canvas";
    this.apply(selection, nodes);
    await this.api.setViewMode(this.mode);
  }

  private apply(selection: string | null, nodes: NodeRef[]) {
    if (this.mode === "canvas") this.ui.showCanvas();
    else this.ui.showDrill(groupToShow(selection, nodes));
  }
}
