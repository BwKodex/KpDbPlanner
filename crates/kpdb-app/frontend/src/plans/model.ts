// The review model of a Plan: which rows the filter shows and which rows are
// accepted. Pure and DOM-free; the panel only draws it. Built for about
// 5,000 rows: a filter pass is one loop with a memoised Group-ancestry test.
import type { PlanRow } from "../generated/PlanRow";

export interface Filter {
  /** Show rows in this Group or any Group inside it. */
  group: string | null;
  /** Show one Object kind (`table`, `view`, `group`, ...). */
  kind: string | null;
  text: string;
}

export interface Counts {
  total: number;
  accepted: number;
  visible: number;
  visibleAccepted: number;
}

export class PlanModel {
  private excluded = new Set<number>();
  private filter: Filter = { group: null, kind: null, text: "" };
  private shown: PlanRow[];
  private parents = new Map<string, string | null>();

  constructor(
    readonly rows: PlanRow[],
    /** Group parents the rows do not tell (Groups that already exist). */
    knownParents: Iterable<[string, string | null]> = [],
  ) {
    for (const [id, parent] of knownParents) this.parents.set(id, parent);
    for (const r of rows) if (r.change === "add_group") this.parents.set(r.id, r.group);
    this.shown = rows;
  }

  /** Groups the rows mention, for the Group filter. */
  groups(): string[] {
    const set = new Set<string>();
    for (const r of this.rows) {
      if (r.object_kind === "group") set.add(r.id);
      else if (r.group) set.add(r.group);
    }
    return [...set].sort();
  }

  kinds(): string[] {
    return [...new Set(this.rows.map((r) => r.object_kind))].sort();
  }

  setFilter(f: Filter): void {
    this.filter = f;
    const inGroup = new Map<string | null, boolean>();
    const within = (start: string | null): boolean => {
      const hit = inGroup.get(start);
      if (hit !== undefined) return hit;
      let g = start;
      let ok = false;
      let guard = 0;
      while (g && guard++ < 64) {
        if (g === f.group) {
          ok = true;
          break;
        }
        g = this.parents.get(g) ?? null;
      }
      inGroup.set(start, ok);
      return ok;
    };
    const text = f.text.trim().toLowerCase();
    this.shown = this.rows.filter((r) => {
      if (f.kind && r.object_kind !== f.kind) return false;
      if (f.group) {
        // a Group's own row belongs to the Group it adds
        const start = r.object_kind === "group" ? r.id : r.group;
        if (!within(start)) return false;
      }
      if (text && !(r.id.toLowerCase().includes(text) || r.summary.toLowerCase().includes(text))) return false;
      return true;
    });
  }

  currentFilter(): Filter {
    return this.filter;
  }

  visible(): PlanRow[] {
    return this.shown;
  }

  isAccepted(r: PlanRow): boolean {
    return !r.selectable || !this.excluded.has(r.index);
  }

  toggle(index: number): void {
    const r = this.rows.find((x) => x.index === index);
    if (!r || !r.selectable) return;
    if (this.excluded.has(index)) this.excluded.delete(index);
    else this.excluded.add(index);
  }

  /** Accept every row the filter shows. */
  acceptVisible(): void {
    for (const r of this.shown) if (r.selectable) this.excluded.delete(r.index);
  }

  /** Leave out every row the filter shows. */
  rejectVisible(): void {
    for (const r of this.shown) if (r.selectable) this.excluded.add(r.index);
  }

  excludedList(): number[] {
    return [...this.excluded].sort((a, b) => a - b);
  }

  counts(): Counts {
    const selectable = this.rows.filter((r) => r.selectable);
    const accepted = selectable.length - this.excluded.size;
    let visibleAccepted = 0;
    for (const r of this.shown) if (this.isAccepted(r)) visibleAccepted++;
    return { total: selectable.length, accepted, visible: this.shown.length, visibleAccepted };
  }
}
