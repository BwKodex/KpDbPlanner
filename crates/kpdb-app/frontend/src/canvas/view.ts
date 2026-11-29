// The canvas widget: owns the SVG, the viewport, pointer gestures (pan, zoom,
// drag a Table or a Group header, collapse, hide) and the small on-canvas
// controls. It holds no model (ADR 0005): every edit is a command to the
// core, and the scene it draws is whatever the controller last fetched.
import type { ChangeEvent } from "../generated/ChangeEvent";
import type { FieldRow } from "../generated/FieldRow";
import type { Scene } from "../generated/Scene";
import type { TableFields } from "../generated/TableFields";
import { sceneBounds } from "../render";
import { fitBounds, initialViewport, panBy, zoomAt, type Point, type Viewport } from "../viewport";
import { dragPosition } from "./drag";
import { drawFrame, type Frame } from "./draw";

/** The commands the canvas sends. `api.ts` implements them over Tauri IPC. */
export interface CanvasApi {
  moveNode(id: string, x: number, y: number, drag: boolean): Promise<ChangeEvent>;
  endDrag(): Promise<void>;
  setCollapsed(id: string, collapsed: boolean): Promise<ChangeEvent>;
  setHidden(ids: string[], hidden: boolean): Promise<ChangeEvent>;
  tableFields(ids: string[]): Promise<TableFields[]>;
}

export interface CanvasDeps {
  /** The scene to draw (the controller's cache). */
  scene(): Scene | null;
  api: CanvasApi;
  /** A node was clicked (`null`: the background). */
  onSelect(id: string | null): void;
  /** Await a command, showing a refusal instead of throwing. */
  run(p: Promise<unknown>): Promise<void>;
  /** Run `fn` before the next paint (default `requestAnimationFrame`). */
  schedule?(fn: () => void): void;
}

/** Screen px drawn beyond each canvas edge, so small pans need no redraw. */
const MARGIN = 300;
/** Pointer travel (px) before a press becomes a drag. */
const DRAG_THRESHOLD = 3;
const SVG_NS = "http://www.w3.org/2000/svg";

interface NodeGesture {
  kind: "node";
  id: string;
  group: boolean;
  startRel: Point;
  from: Point;
  moved: boolean;
  sent: Point | null;
  pending: Point | null;
  busy: Promise<void> | null;
  done: boolean;
  ended: boolean;
  preview: Point | null;
}
interface PanGesture {
  kind: "pan";
  last: Point;
  moved: boolean;
}

export class CanvasView {
  viewport: Viewport = initialViewport();
  selectedId: string | null = null;
  /** Objects changed externally, outlined for a moment (#32). */
  highlight: ReadonlySet<string> = new Set();
  lastFrame: Frame | null = null;
  lastDrawMs = 0;

  private svg: SVGSVGElement;
  private world: SVGGElement;
  private statsEl: HTMLElement;
  private hideBtn: HTMLButtonElement;
  private collapseBtn: HTMLButtonElement;
  private hiddenBtn: HTMLButtonElement;
  private hiddenList: HTMLElement;
  private fields = new Map<string, FieldRow[]>();
  private fieldsFor: Scene | null = null;
  private loadingFields = false;
  private gesture: NodeGesture | PanGesture | null = null;
  private queued = false;
  private rendered: { scale: number; x0: number; y0: number; x1: number; y1: number } | null = null;
  private hiddenShown: Scene["hidden"] | null = null;

  constructor(
    private wrap: HTMLElement,
    private deps: CanvasDeps,
  ) {
    this.svg = document.createElementNS(SVG_NS, "svg");
    this.svg.id = "canvas";
    this.world = document.createElementNS(SVG_NS, "g");
    this.svg.appendChild(this.world);
    wrap.appendChild(this.svg);

    const controls = document.createElement("div");
    controls.className = "canvas-controls";
    controls.innerHTML =
      '<button type="button" data-action="collapse" disabled>Collapse</button>' +
      '<button type="button" data-action="hide" disabled>Hide group</button>' +
      '<button type="button" data-action="hidden-list">Hidden (0)</button>' +
      '<div class="hidden-list" hidden></div>';
    wrap.appendChild(controls);
    this.collapseBtn = controls.querySelector("[data-action=collapse]")!;
    this.hideBtn = controls.querySelector("[data-action=hide]")!;
    this.hiddenBtn = controls.querySelector("[data-action=hidden-list]")!;
    this.hiddenList = controls.querySelector(".hidden-list")!;
    this.collapseBtn.addEventListener("click", () => this.toggleCollapseSelected());
    this.hideBtn.addEventListener("click", () => this.hideSelected());
    this.hiddenBtn.addEventListener("click", () => {
      this.hiddenList.hidden = !this.hiddenList.hidden;
    });
    this.hiddenList.addEventListener("click", (e) => {
      const id = (e.target as Element).closest("[data-show]")?.getAttribute("data-show");
      if (id) void this.deps.run(this.deps.api.setHidden([id], false));
    });

    this.statsEl = document.createElement("div");
    this.statsEl.className = "canvas-stats";
    wrap.appendChild(this.statsEl);

    this.svg.addEventListener("wheel", (e) => this.onWheel(e), { passive: false });
    this.svg.addEventListener("pointerdown", (e) => this.onDown(e));
    this.svg.addEventListener("pointermove", (e) => this.onMove(e));
    this.svg.addEventListener("pointerup", (e) => this.onUp(e));
    this.svg.addEventListener("dblclick", (e) => this.onDouble(e));
  }

  // ---- public ----------------------------------------------------------

  setViewport(v: Viewport) {
    this.viewport = v;
  }

  /** The scene changed (a change event or theme switch): redraw from it. */
  sceneChanged() {
    this.redraw();
  }

  fit() {
    const scene = this.deps.scene();
    this.viewport = scene ? fitBounds(sceneBounds(scene), this.size(), 40) : initialViewport();
    this.redraw();
  }

  /** Centre the view on a node (when the problems panel navigates to it). */
  reveal(id: string) {
    const n = this.deps.scene()?.nodes.find((x) => x.id === id);
    if (!n) return;
    const { w, h } = this.size();
    const v = this.viewport;
    this.viewport = { ...v, tx: w / 2 - (n.x + n.w / 2) * v.scale, ty: h / 2 - (n.y + n.h / 2) * v.scale };
    this.redraw();
  }

  setSelected(id: string | null) {
    this.selectedId = id;
    this.redraw();
  }

  setHighlight(ids: ReadonlySet<string>) {
    this.highlight = ids;
    this.redraw();
  }

  hideSelected() {
    const g = this.selectedGroup();
    if (g) void this.deps.run(this.deps.api.setHidden([g.id], true));
  }

  toggleCollapseSelected() {
    const g = this.selectedGroup();
    if (g) void this.deps.run(this.deps.api.setCollapsed(g.id, !g.collapsed));
  }

  /** Draw the current scene now. */
  redraw() {
    const scene = this.deps.scene();
    if (scene !== this.fieldsFor) {
      this.fields = new Map();
      this.fieldsFor = scene;
    }
    if (!scene) {
      this.world.innerHTML = "";
      this.updateControls(null);
      return;
    }
    const t0 = performance.now();
    const size = this.size();
    const frame = drawFrame({
      scene,
      viewport: this.viewport,
      size,
      selectedId: this.selectedId,
      highlight: this.highlight,
      fields: this.fields,
      margin: MARGIN,
    });
    this.world.innerHTML = frame.html;
    this.applyTransform();
    this.applyPreview();
    this.lastDrawMs = performance.now() - t0;
    this.lastFrame = frame;
    const v = this.viewport;
    this.rendered = {
      scale: v.scale,
      x0: (-v.tx - MARGIN) / v.scale,
      y0: (-v.ty - MARGIN) / v.scale,
      x1: (size.w - v.tx + MARGIN) / v.scale,
      y1: (size.h - v.ty + MARGIN) / v.scale,
    };
    this.statsEl.textContent = `${frame.drawn} nodes · ${frame.links} links · ${frame.level} · ${this.lastDrawMs.toFixed(1)} ms`;
    this.updateControls(scene);
    if (frame.needFields.length > 0) void this.loadFields(frame.needFields, scene);
  }

  // ---- drawing ---------------------------------------------------------

  private size() {
    return { w: this.wrap.clientWidth, h: this.wrap.clientHeight };
  }

  private applyTransform() {
    const v = this.viewport;
    this.world.setAttribute("transform", `translate(${v.tx} ${v.ty}) scale(${v.scale})`);
  }

  private requestRedraw() {
    if (this.queued) return;
    this.queued = true;
    (this.deps.schedule ?? ((fn) => requestAnimationFrame(fn)))(() => {
      this.queued = false;
      this.redraw();
    });
  }

  /** After a pan: redraw only when the view leaves the margin that was drawn. */
  private afterPan() {
    this.applyTransform();
    const r = this.rendered;
    const v = this.viewport;
    const { w, h } = this.size();
    if (
      !r ||
      -v.tx / v.scale < r.x0 ||
      -v.ty / v.scale < r.y0 ||
      (w - v.tx) / v.scale > r.x1 ||
      (h - v.ty) / v.scale > r.y1
    ) {
      this.requestRedraw();
    }
  }

  private async loadFields(ids: string[], scene: Scene) {
    if (this.loadingFields) return;
    this.loadingFields = true;
    try {
      const rows = await this.deps.api.tableFields(ids);
      if (scene !== this.fieldsFor) return; // stale: a newer scene resets the cache
      for (const id of ids) this.fields.set(id, []); // asked: do not ask again
      for (const t of rows) this.fields.set(t.id, t.fields);
    } catch {
      if (scene === this.fieldsFor) for (const id of ids) this.fields.set(id, []);
    } finally {
      this.loadingFields = false;
    }
    if (scene === this.fieldsFor) this.requestRedraw();
  }

  private selectedGroup() {
    const n = this.deps.scene()?.nodes.find((n) => n.id === this.selectedId);
    return n && n.kind === "group" ? n : null;
  }

  private updateControls(scene: Scene | null) {
    const g = this.selectedGroup();
    this.hideBtn.disabled = !g;
    this.collapseBtn.disabled = !g;
    this.collapseBtn.textContent = g?.collapsed ? "Expand" : "Collapse";
    const hidden = scene?.hidden ?? [];
    this.hiddenBtn.textContent = `Hidden (${hidden.length})`;
    if (hidden !== this.hiddenShown) {
      this.hiddenShown = hidden;
      const esc = (s: string) => s.replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);
      this.hiddenList.innerHTML = hidden.length
        ? hidden
            .map(
              (h) =>
                `<div class="hidden-item"><span>${esc(h.label)}</span><button type="button" data-show="${esc(h.id)}">Show</button></div>`,
            )
            .join("")
        : '<div class="muted">Nothing is hidden.</div>';
    }
  }

  // ---- pointer ---------------------------------------------------------

  private point(e: MouseEvent): Point {
    const r = this.svg.getBoundingClientRect();
    return { x: e.clientX - (r.left || 0), y: e.clientY - (r.top || 0) };
  }

  private onWheel(e: WheelEvent) {
    e.preventDefault();
    const at = this.point(e);
    const v = this.viewport;
    if (e.ctrlKey || e.metaKey) {
      this.viewport = zoomAt(v, at, Math.exp(-e.deltaY * 0.01));
    } else if (e.shiftKey || e.altKey) {
      this.viewport = zoomAt(v, at, Math.exp(-e.deltaY * 0.0015));
    } else {
      // trackpad two-finger scroll pans; a plain wheel zooms
      this.viewport =
        e.deltaMode === 0 && Math.abs(e.deltaX) + Math.abs(e.deltaY) < 50 && !Number.isInteger(e.deltaY)
          ? panBy(v, -e.deltaX, -e.deltaY)
          : zoomAt(v, at, Math.exp(-e.deltaY * 0.0015));
    }
    if (this.viewport.scale !== v.scale) {
      this.applyTransform();
      this.requestRedraw(); // detail level and title position follow the zoom
    } else this.afterPan();
  }

  private onDown(e: MouseEvent) {
    if (e.button !== 0) return;
    const target = e.target as Element;
    const hit = target.closest?.("[data-id]") ?? null;
    const id = hit?.getAttribute("data-id") ?? null;
    const node = id ? this.deps.scene()?.nodes.find((n) => n.id === id) : undefined;
    const from = this.point(e);
    this.svg.setPointerCapture?.((e as PointerEvent).pointerId);
    const grabs =
      node && (node.kind !== "group" || node.collapsed || target.getAttribute("data-part") === "header");
    if (node && grabs) {
      this.gesture = {
        kind: "node",
        id: node.id,
        group: node.kind === "group",
        startRel: { x: node.rel_x, y: node.rel_y },
        from,
        moved: false,
        sent: null,
        pending: null,
        busy: null,
        done: false,
        ended: false,
        preview: null,
      };
    } else {
      this.gesture = { kind: "pan", last: from, moved: false };
      this.svg.classList.add("panning");
      // a click on a Group's body selects the Group; empty space clears
      this.clickTarget = id && node ? id : null;
    }
    if (node && grabs) this.clickTarget = node.id;
  }

  private clickTarget: string | null = null;

  private onMove(e: MouseEvent) {
    const g = this.gesture;
    if (!g) return;
    const now = this.point(e);
    if (g.kind === "pan") {
      const dx = now.x - g.last.x;
      const dy = now.y - g.last.y;
      if (Math.abs(dx) + Math.abs(dy) > DRAG_THRESHOLD) g.moved = true;
      if (!g.moved) return;
      g.last = now;
      this.viewport = panBy(this.viewport, dx, dy);
      this.afterPan();
      return;
    }
    if (!g.moved && Math.abs(now.x - g.from.x) + Math.abs(now.y - g.from.y) <= DRAG_THRESHOLD) return;
    g.moved = true;
    const pos = dragPosition({ rel: g.startRel, from: g.from, to: now, scale: this.viewport.scale });
    if (pos.x === g.startRel.x && pos.y === g.startRel.y && !g.sent) return;
    g.pending = pos;
    g.preview = g.group ? null : pos;
    this.applyPreview();
    this.pump(g);
  }

  /** Send the latest pending position, one command at a time. */
  private pump(g: NodeGesture) {
    if (g.busy) return;
    g.busy = (async () => {
      while (g.pending) {
        const p = g.pending;
        g.pending = null;
        if (g.sent && g.sent.x === p.x && g.sent.y === p.y) continue;
        g.sent = p;
        await this.deps.run(this.deps.api.moveNode(g.id, p.x, p.y, true));
      }
      g.busy = null;
      if (g.done && !g.ended) {
        g.ended = true;
        await this.deps.run(this.deps.api.endDrag());
      }
    })();
  }

  /** Show a dragged Table at its target before the core confirms it. */
  private applyPreview() {
    const g = this.gesture;
    if (!g || g.kind !== "node" || !g.preview) return;
    const el = this.world.querySelector(`[data-id="${g.id.replace(/["\\]/g, "\\$&")}"]`);
    const n = this.deps.scene()?.nodes.find((n) => n.id === g.id);
    if (!el || !n) return;
    const dx = g.preview.x - n.rel_x;
    const dy = g.preview.y - n.rel_y;
    if (dx || dy) el.setAttribute("transform", `translate(${dx} ${dy})`);
  }

  private onUp(e: MouseEvent) {
    const g = this.gesture;
    this.gesture = null;
    this.svg.classList.remove("panning");
    if (!g) return;
    if (g.kind === "node" && g.moved) {
      g.done = true;
      if (!g.busy) this.pump(g);
      return;
    }
    if (!g.moved) {
      void e;
      const id = this.clickTarget;
      this.selectedId = id;
      this.deps.onSelect(id);
      this.redraw();
    }
  }

  private onDouble(e: MouseEvent) {
    const el = (e.target as Element).closest?.("[data-id]");
    const id = el?.getAttribute("data-id");
    const n = id ? this.deps.scene()?.nodes.find((n) => n.id === id) : undefined;
    if (!n || n.kind !== "group") return;
    const onHeader = (e.target as Element).getAttribute("data-part") === "header";
    if (onHeader || n.collapsed) void this.deps.run(this.deps.api.setCollapsed(n.id, !n.collapsed));
  }
}
