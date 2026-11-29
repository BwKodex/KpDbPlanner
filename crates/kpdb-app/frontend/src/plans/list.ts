// A virtualised list: only the rows in view (plus a little overscan) are in
// the DOM, so a Plan of 5,000 tables scrolls and filters without building
// 5,000 elements. Fixed row height keeps the arithmetic trivial.

export function visibleRange(
  scrollTop: number,
  viewportHeight: number,
  rowHeight: number,
  count: number,
  overscan = 8,
): { start: number; end: number } {
  if (count <= 0) return { start: 0, end: 0 };
  const first = Math.floor(scrollTop / rowHeight);
  const last = Math.ceil((scrollTop + viewportHeight) / rowHeight);
  return {
    start: Math.max(0, Math.min(count, first - overscan)),
    end: Math.max(0, Math.min(count, last + overscan)),
  };
}

export interface VirtualListOptions<T> {
  rowHeight: number;
  /** The height of the visible window (the host's own height in the real UI). */
  viewportHeight?: () => number;
  render(item: T, el: HTMLElement, index: number): void;
}

export class VirtualList<T> {
  private items: T[] = [];
  private spacer: HTMLElement;
  private pool: HTMLElement[] = [];
  private range = { start: 0, end: 0 };

  constructor(
    private host: HTMLElement,
    private opts: VirtualListOptions<T>,
  ) {
    host.classList.add("vlist");
    this.spacer = document.createElement("div");
    this.spacer.className = "vspacer";
    host.appendChild(this.spacer);
    host.addEventListener("scroll", () => this.draw());
  }

  setItems(items: T[]): void {
    this.items = items;
    this.spacer.style.height = `${items.length * this.opts.rowHeight}px`;
    this.range = { start: -1, end: -1 };
    this.draw();
  }

  /** Redraw the rows in view (after their content changed). */
  refresh(): void {
    this.range = { start: -1, end: -1 };
    this.draw();
  }

  scrollTo(top: number): void {
    this.host.scrollTop = top;
    this.draw();
  }

  private draw(): void {
    const height = this.opts.viewportHeight?.() ?? (this.host.clientHeight || 400);
    const r = visibleRange(this.host.scrollTop, height, this.opts.rowHeight, this.items.length);
    if (r.start === this.range.start && r.end === this.range.end) return;
    this.range = r;
    const need = r.end - r.start;
    while (this.pool.length < need) {
      const el = document.createElement("div");
      el.className = "vrow";
      this.spacer.appendChild(el);
      this.pool.push(el);
    }
    for (let i = 0; i < this.pool.length; i++) {
      const el = this.pool[i];
      if (i >= need) {
        el.hidden = true;
        continue;
      }
      const index = r.start + i;
      el.hidden = false;
      el.style.height = `${this.opts.rowHeight}px`;
      el.style.transform = `translateY(${index * this.opts.rowHeight}px)`;
      el.dataset.index = String(index);
      this.opts.render(this.items[index], el, index);
    }
  }
}
