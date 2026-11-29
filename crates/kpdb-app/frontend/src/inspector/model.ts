// Which Object or Group the inspector shows, and keeping it current. Like
// the controller's caches (ADR 0005) the Inspector is thrown away and
// refetched on every change event: the core, not the frontend, decides what
// an edit, an undo or a reload did.
import type { ChangeEvent } from "../generated/ChangeEvent";
import type { CommandError } from "../generated/CommandError";
import type { Inspector } from "../generated/Inspector";

export interface InspectorReadApi {
  inspector(id: string): Promise<Inspector>;
}

export class InspectorModel {
  private id: string | null = null;
  private seq = 0;

  constructor(
    private api: InspectorReadApi,
    private show: (i: Inspector | null) => void,
    /** The inspected Object or Group no longer exists (deleted, or undone away). */
    private onGone: (id: string) => void = () => {},
  ) {}

  get inspected(): string | null {
    return this.id;
  }

  async inspect(id: string | null): Promise<void> {
    this.id = id;
    await this.refresh();
  }

  async handleChange(_ev: ChangeEvent): Promise<void> {
    if (this.id !== null) await this.refresh();
  }

  private async refresh(): Promise<void> {
    const id = this.id;
    const seq = ++this.seq;
    if (id === null) {
      this.show(null);
      return;
    }
    try {
      const insp = await this.api.inspector(id);
      if (seq === this.seq) this.show(insp);
    } catch (e) {
      if (seq !== this.seq) return;
      if ((e as CommandError | undefined)?.diagnostics?.[0]?.code === "KP1501") {
        this.id = null;
        this.show(null);
        this.onGone(id);
      } else {
        throw e;
      }
    }
  }
}
