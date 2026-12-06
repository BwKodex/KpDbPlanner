// The canvas widget: owns the SVG, the viewport, pointer gestures (pan, zoom,
// drag a Table or a Group header, collapse, hide) and the small on-canvas
// controls. It holds no model (ADR 0005): every edit is a command to the
// core, and the scene it draws is whatever the controller last fetched.
import type { ChangeEvent } from "../generated/ChangeEvent";
import type { FieldRow } from "../generated/FieldRow";
import type { LinkDetails } from "../generated/LinkDetails";
import type { Scene } from "../generated/Scene";
import type { SceneLink } from "../generated/SceneLink";
import type { SceneNode } from "../generated/SceneNode";
import type { TableFields } from "../generated/TableFields";
import { showMarkdown } from "../markdown/commentEditor";
import { sceneBounds } from "../render";
import { initToolbar, setIcon, setTip } from "../toolbar";
import { fitBounds, initialViewport, panBy, toWorld, zoomAt, type Point, type Viewport } from "../viewport";
import { dragPosition } from "./drag";
import { drawFrame, type Frame } from "./draw";
import { describeLink, nearestLink } from "./linkTip";
import { linksVisible } from "./lod";
import { boxOf, cornerRadius, endMarks, linkSvg, markSize, roundedPath, routerFor } from "./routing";
import { deepestGroupAt, dropTarget, fieldRowAt, marqueeIds, topLevelIds } from "./gestures/geometry";
import type { GestureHooks } from "./gestures/hooks";
import { SelectionBar } from "./gestures/selectionBar";

/** The commands the canvas sends. `api.ts` implements them over Tauri IPC. */
export interface CanvasApi {
  moveNode(id: string, x: number, y: number, drag: boolean): Promise<ChangeEvent>;
  endDrag(): Promise<void>;
  setCollapsed(id: string, collapsed: boolean): Promise<ChangeEvent>;
  setHidden(ids: string[], hidden: boolean): Promise<ChangeEvent>;
  tableFields(ids: string[]): Promise<TableFields[]>;
  /** What a link means, for its tooltip. Without it links have no tooltip. */
  linkDetails?(from: string, to: string, kind: string, name: string): Promise<LinkDetails>;
  /** An Object's comment, for the popup over a Table. Without it there are no comment popups. */
  objectDetails?(id: string): Promise<{ comment: string | null }>;
}

export interface CanvasDeps {
  /** The scene to draw (the controller's cache). */
  scene(): Scene | null;
  api: CanvasApi;
  /** A node was clicked (`null`: the background). */
  onSelect(id: string | null): void;
  /** Await a command, showing a refusal instead of throwing. `false`: it was refused. */
  run(p: Promise<unknown>): Promise<boolean | void>;
  /** Run `fn` before the next paint (default `requestAnimationFrame`). */
  schedule?(fn: () => void): void;
  /** The editing gestures (multi-select, drop into Groups, foreign key drag, create). Without it the canvas only arranges. */
  gestures?: GestureHooks;
  /** The pop-up of Table comments was turned on or off with the tool rail's button. */
  onCommentPopups?(on: boolean): void;
}

/** Screen px drawn beyond each canvas edge, so small pans need no redraw. */
const MARGIN = 300;
/** Pointer travel (px) before a press becomes a drag. */
const DRAG_THRESHOLD = 3;
/** How far (screen px) outside its own Group a Table can be dropped and still stay in it. */
const DROP_STAY_PX = 40;
const SVG_NS = "http://www.w3.org/2000/svg";
/** How close (screen px) the pointer must be to a link's line to hover it. */
const LINK_HIT_PX = 6;
/** How long (ms) the pointer rests on a Table before its comment pops up. */
const COMMENT_POPUP_DELAY_MS = 350;

/** Node lookup and children by parent, built once per scene for the drag preview. */
const previewIndexes = new WeakMap<Scene, { byId: Map<string, SceneNode>; kids: Map<string, string[]> }>();
function previewIndex(scene: Scene) {
  let ix = previewIndexes.get(scene);
  if (!ix) {
    const kids = new Map<string, string[]>();
    for (const c of scene.nodes) {
      if (!c.parent) continue;
      const l = kids.get(c.parent);
      if (l) l.push(c.id);
      else kids.set(c.parent, [c.id]);
    }
    ix = { byId: new Map(scene.nodes.map((n) => [n.id, n])), kids };
    previewIndexes.set(scene, ix);
  }
  return ix;
}

interface Mover {
  id: string;
  group: boolean;
  startRel: Point;
  parent: string | null;
}
interface NodeGesture {
  kind: "node";
  /** The node that was pressed. */
  id: string;
  /** Everything that moves with it (the selection, when it was pressed). */
  movers: Mover[];
  from: Point;
  moved: boolean;
  /**
   * The scene as it was when the drag began. A drag only moves a preview; the
   * core hears about it once, on release. Drop targets are taken from this
   * scene, because a Group's frame is derived from what it holds and would
   * otherwise follow the dragged Table.
   */
  scene0: Scene | null;
  /** Where the pointer is now (screen px), and the preview it gives. */
  pointer: Point;
  preview: Map<string, Point> | null;
  /** A preview update is waiting for the next frame. */
  frame: boolean;
  /** The elements being previewed, found once per drawing of the scene. */
  cache: { gen: number; nodes: Map<string, Element[]>; links: Element[]; linkObjs: (SceneLink | undefined)[] } | null;
}
interface PanGesture {
  kind: "pan";
  last: Point;
  moved: boolean;
}
/** Press on a Field row: dragging it to another Table starts a foreign key. */
interface FieldGesture {
  kind: "field";
  table: string;
  field: string;
  from: Point;
  moved: boolean;
}
interface MarqueeGesture {
  kind: "marquee";
  from: Point;
  moved: boolean;
}
/** A press that only toggles the selection or places a new node when released. */
interface ClickGesture {
  kind: "click";
  id: string | null;
  mode: "toggle" | "place";
  from: Point;
  moved: boolean;
}
type Gesture = NodeGesture | PanGesture | FieldGesture | MarqueeGesture | ClickGesture;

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
  private hiddenBadge: HTMLElement;
  private controls: HTMLElement;
  private popupBtn: HTMLButtonElement;
  private pop: HTMLElement;
  private popFor: string | null = null;
  private popTimer: ReturnType<typeof setTimeout> | undefined;
  private popDetails = new Map<string, Promise<{ comment: string | null }>>();
  private popScene: Scene | null = null;
  /** Table comments pop up when the pointer rests on a Table (on by default). */
  commentPopups = true;
  private hiddenList: HTMLElement;
  private fields = new Map<string, FieldRow[]>();
  private fieldsFor: Scene | null = null;
  private loadingFields = false;
  private gesture: Gesture | null = null;
  private selection = new Set<string>();
  private placing: "table" | "group" | null = null;
  private bar: SelectionBar | null = null;
  private overlay: SVGElement | null = null;
  private tip: HTMLElement;
  private hoverLink: SceneLink | null = null;
  private hoverEl: SVGElement | null = null;
  private tipDetails = new Map<string, Promise<LinkDetails>>();
  private tipFor: Scene | null = null;
  /** Counts drawings of the scene, so a drag knows when its elements are stale. */
  private drawGen = 0;
  private highlighted: Element | null = null;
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
    controls.className = "canvas-controls tool-rail";
    controls.setAttribute("role", "toolbar");
    controls.setAttribute("aria-orientation", "vertical");
    controls.setAttribute("aria-label", "Canvas tools");
    const hooks = deps.gestures;
    const tool = (action: string, icon: string, tip: string, extra = "") =>
      `<button type="button" class="tb-btn" data-action="${action}" data-icon="${icon}" data-tip="${tip}"${extra}></button>`;
    controls.innerHTML =
      (hooks
        ? tool("new-table", "add-table", "New table: click the canvas to place it") +
          tool("new-group", "add-group", "New group: click the canvas to place it") +
          '<hr class="rail-sep" />'
        : "") +
      tool("collapse", "collapse-group", "Collapse or expand the selected group (select a group first)", " disabled") +
      tool("hide", "hide-group", "Hide the selected group (select a group first)", " disabled") +
      '<span class="rail-item">' +
      tool("hidden-list", "hidden-list", "Hidden groups and objects: show them again") +
      '<div class="hidden-list" hidden></div></span>' +
      '<hr class="rail-sep" />' +
      tool("comment-popups", "comment-popup", "Table comment popups: on (click to turn off)", ' aria-pressed="true"');
    initToolbar(controls);
    wrap.appendChild(controls);
    this.controls = controls;
    this.collapseBtn = controls.querySelector("[data-action=collapse]")!;
    this.hideBtn = controls.querySelector("[data-action=hide]")!;
    this.hiddenBtn = controls.querySelector("[data-action=hidden-list]")!;
    this.hiddenBadge = document.createElement("span");
    this.hiddenBadge.className = "rail-badge";
    this.hiddenBadge.hidden = true;
    this.hiddenBtn.append(this.hiddenBadge);
    this.hiddenList = controls.querySelector(".hidden-list")!;
    this.popupBtn = controls.querySelector("[data-action=comment-popups]")!;
    this.collapseBtn.addEventListener("click", () => this.toggleCollapseSelected());
    this.hideBtn.addEventListener("click", () => this.hideSelected());
    this.hiddenBtn.addEventListener("click", () => {
      this.hiddenList.hidden = !this.hiddenList.hidden;
    });
    this.popupBtn.addEventListener("click", () => {
      this.setCommentPopups(!this.commentPopups);
      deps.onCommentPopups?.(this.commentPopups);
    });
    this.hiddenList.addEventListener("click", (e) => {
      const id = (e.target as Element).closest("[data-show]")?.getAttribute("data-show");
      if (id) void this.deps.run(this.deps.api.setHidden([id], false));
    });

    if (hooks) {
      controls.querySelector("[data-action=new-table]")!.addEventListener("click", () => this.startPlacing("table"));
      controls.querySelector("[data-action=new-group]")!.addEventListener("click", () => this.startPlacing("group"));
      const barHost = document.createElement("div");
      barHost.className = "selection-bar";
      wrap.appendChild(barHost);
      this.bar = new SelectionBar(barHost, { bulk: hooks.bulk, api: hooks.api, run: async (p) => void (await deps.run(p)) });
    }
    // keys work with or without the editing gestures (Escape cancels a drag)
    wrap.tabIndex = 0;
    wrap.addEventListener("keydown", (e) => this.onKey(e));

    this.statsEl = document.createElement("div");
    this.statsEl.className = "canvas-stats";
    wrap.appendChild(this.statsEl);

    this.tip = document.createElement("div");
    this.tip.className = "link-tip";
    this.tip.hidden = true;
    this.tip.setAttribute("role", "tooltip");
    wrap.appendChild(this.tip);

    this.pop = document.createElement("div");
    this.pop.className = "comment-pop md-preview";
    this.pop.hidden = true;
    this.pop.setAttribute("role", "tooltip");
    wrap.appendChild(this.pop);

    this.svg.addEventListener("wheel", (e) => this.onWheel(e), { passive: false });
    this.svg.addEventListener("pointerdown", (e) => this.onDown(e));
    this.svg.addEventListener("pointermove", (e) => this.onMove(e));
    this.svg.addEventListener("pointerleave", () => {
      this.clearHover();
      this.hidePop();
    });
    this.svg.addEventListener("pointerdown", () => this.hidePop());
    this.svg.addEventListener("pointerup", (e) => this.onUp(e));
    this.svg.addEventListener("pointercancel", () => this.cancelDrag());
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
    this.selection = new Set(id ? [id] : []);
    this.redraw();
  }

  setHighlight(ids: ReadonlySet<string>) {
    this.highlight = ids;
    this.redraw();
  }

  /** Turn the pop-up of Table comments on or off (the button shows which). */
  setCommentPopups(on: boolean) {
    this.commentPopups = on;
    this.popupBtn.setAttribute("aria-pressed", String(on));
    setIcon(this.popupBtn, on ? "comment-popup" : "comment-popup-off");
    setTip(this.popupBtn, `Table comment popups: ${on ? "on (click to turn off)" : "off (click to turn on)"}`);
    if (!on) this.hidePop();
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
    if (this.selection.size > 0) {
      // what was deleted, hidden or undone away is no longer selected
      const present = new Set(scene.nodes.map((n) => n.id));
      for (const id of [...this.selection]) if (!present.has(id)) this.selection.delete(id);
    }
    const t0 = performance.now();
    const size = this.size();
    const frame = drawFrame({
      scene,
      viewport: this.viewport,
      size,
      selectedId: this.selectedId,
      selectedIds: this.selection,
      highlight: this.highlight,
      fields: this.fields,
      margin: MARGIN,
    });
    this.world.innerHTML = frame.html;
    this.drawGen++;
    this.hoverEl = null;
    this.hoverLink = null;
    this.tip.hidden = true;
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
    // the canvas sits to the right of the tool rail
    return { w: this.wrap.clientWidth - this.controls.offsetWidth, h: this.wrap.clientHeight };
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

  /** Pan by a screen-pixel delta, as a drag of the empty canvas does (the perf measurement drives this). */
  panBy(dx: number, dy: number) {
    this.viewport = panBy(this.viewport, dx, dy);
    this.afterPan();
  }

  /** Zoom around a screen point, as the wheel does (the perf measurement drives this). */
  zoomBy(at: Point, factor: number) {
    this.viewport = zoomAt(this.viewport, at, factor);
    this.applyTransform();
    this.requestRedraw(); // detail level and title position follow the zoom
  }

  /** Run a redraw that a pan or zoom queued, now. True when one was due. */
  flushQueuedRedraw(): boolean {
    if (!this.queued) return false;
    this.queued = false;
    this.redraw();
    return true;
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
    if (this.selection.size > 1) return null;
    const n = this.deps.scene()?.nodes.find((n) => n.id === this.selectedId);
    return n && n.kind === "group" ? n : null;
  }

  private updateControls(scene: Scene | null) {
    if (this.bar) {
      const nodes = scene ? scene.nodes.filter((n) => this.selection.has(n.id)) : [];
      this.bar.update(
        nodes,
        scene ? scene.nodes.filter((n) => n.kind === "group").map((n) => ({ id: n.id, label: n.label })) : [],
      );
    }
    const g = this.selectedGroup();
    this.hideBtn.disabled = !g;
    this.collapseBtn.disabled = !g;
    setIcon(this.collapseBtn, g?.collapsed ? "expand-group" : "collapse-group");
    setTip(
      this.collapseBtn,
      g ? (g.collapsed ? "Expand the selected group" : "Collapse the selected group") : "Collapse or expand the selected group (select a group first)",
    );
    setTip(this.hideBtn, g ? "Hide the selected group" : "Hide the selected group (select a group first)");
    const hidden = scene?.hidden ?? [];
    this.hiddenBadge.textContent = hidden.length ? String(hidden.length) : "";
    this.hiddenBadge.hidden = hidden.length === 0;
    setTip(this.hiddenBtn, `Hidden groups and objects (${hidden.length}): show them again`);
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
    this.hidePop();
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
    this.wrap.focus?.({ preventScroll: true });
    const target = e.target as Element;
    const hit = target.closest?.("[data-id]") ?? null;
    const id = hit?.getAttribute("data-id") ?? null;
    const scene = this.deps.scene();
    const node = id ? scene?.nodes.find((n) => n.id === id) : undefined;
    const from = this.point(e);
    this.svg.setPointerCapture?.((e as PointerEvent).pointerId);
    const hooks = this.deps.gestures;
    const additive = e.shiftKey || e.ctrlKey || e.metaKey;
    const grabs =
      node && (node.kind !== "group" || node.collapsed || target.getAttribute("data-part") === "header");

    if (hooks && this.placing) {
      this.gesture = { kind: "click", id: null, mode: "place", from, moved: false };
      return;
    }
    const fieldEl = hooks && !additive ? target.closest?.("[data-field]") : null;
    if (hooks && fieldEl && node && node.kind === "table") {
      this.gesture = { kind: "field", table: node.id, field: fieldEl.getAttribute("data-field")!, from, moved: false };
      return;
    }
    if (hooks && additive && node && grabs) {
      this.gesture = { kind: "click", id: node.id, mode: "toggle", from, moved: false };
      return;
    }
    if (hooks && additive) {
      this.gesture = { kind: "marquee", from, moved: false };
      return;
    }
    if (node && grabs) {
      let movers = [node];
      if (hooks && this.selection.has(node.id) && this.selection.size > 1 && scene) {
        const top = topLevelIds(scene, [...this.selection]);
        if (top.includes(node.id)) movers = top.map((t) => scene.nodes.find((n) => n.id === t)!);
      }
      this.gesture = {
        kind: "node",
        id: node.id,
        movers: movers.map((n) => ({
          id: n.id,
          group: n.kind === "group",
          startRel: { x: n.rel_x, y: n.rel_y },
          parent: n.parent,
        })),
        from,
        moved: false,
        scene0: scene ?? null,
        pointer: from,
        preview: null,
        frame: false,
        cache: null,
      };
      this.clickTarget = node.id;
    } else {
      this.gesture = { kind: "pan", last: from, moved: false };
      this.svg.classList.add("panning");
      // a click on a Group's body selects the Group; empty space clears
      this.clickTarget = id && node ? id : null;
    }
  }

  private clickTarget: string | null = null;

  private onMove(e: MouseEvent) {
    const g = this.gesture;
    if (!g) {
      this.hoverAt(e);
      return;
    }
    this.clearHover();
    this.hidePop();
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
    if (g.kind === "click") return;
    if (g.kind === "marquee") {
      this.drawOverlay("rect", "marquee", {
        x: Math.min(g.from.x, now.x),
        y: Math.min(g.from.y, now.y),
        width: Math.abs(now.x - g.from.x),
        height: Math.abs(now.y - g.from.y),
      });
      return;
    }
    if (g.kind === "field") {
      this.drawOverlay("line", "fk-drag", { x1: g.from.x, y1: g.from.y, x2: now.x, y2: now.y });
      this.markTarget(this.tableAt(toWorld(this.viewport, now))?.id ?? null, "fk-target");
      return;
    }
    // A drag moves a preview; the core hears about it on release.
    g.pointer = now;
    if (!g.frame) {
      g.frame = true;
      (this.deps.schedule ?? ((fn) => requestAnimationFrame(fn)))(() => {
        g.frame = false;
        if (this.gesture === g) this.updateDrag(g);
      });
    }
  }

  /** Where each dragged node is for the pointer at `at`, snapped to the grid. */
  private dragPositions(g: NodeGesture, at: Point): Map<string, Point> {
    return new Map(
      g.movers.map((m) => [m.id, dragPosition({ rel: m.startRel, from: g.from, to: at, scale: this.viewport.scale })]),
    );
  }

  /** Where Tables released with the pointer at `at` would go (see `dropTarget`). */
  private dropTargetFor(g: NodeGesture, at: Point): string | null | undefined {
    if (!this.deps.gestures || !g.scene0 || g.movers.some((m) => m.group)) return undefined;
    return dropTarget(
      g.scene0,
      toWorld(this.viewport, at),
      new Set(g.movers.map((m) => m.id)),
      g.movers.map((m) => m.parent),
      DROP_STAY_PX / this.viewport.scale,
    );
  }

  /** Show the drag at the pointer: the preview, and the Group it would drop into. */
  private updateDrag(g: NodeGesture) {
    g.preview = this.dragPositions(g, g.pointer);
    this.applyPreview();
    const to = this.dropTargetFor(g, g.pointer);
    this.markTarget(typeof to === "string" ? to : null, "drop-target");
  }

  // ---- link tooltip ----------------------------------------------------

  /** Outline the link under the pointer and explain it in a tooltip. */
  private hoverAt(e: MouseEvent) {
    const scene = this.deps.scene();
    const api = this.deps.api;
    this.popupAt(e, scene);
    if (!scene || !api.linkDetails || !linksVisible(this.viewport.scale)) return this.clearHover();
    // over a Table or a control the pointer is not "on" a line, even if one passes under it
    if ((e.target as Element | null)?.closest?.(".node, .canvas-controls, .selection-bar")) return this.clearHover();
    const at = this.point(e);
    const link = nearestLink(scene, toWorld(this.viewport, at), LINK_HIT_PX / this.viewport.scale);
    if (!link) return this.clearHover();
    if (scene !== this.tipFor) {
      this.tipDetails = new Map();
      this.tipFor = scene;
    }
    if (link !== this.hoverLink) {
      this.hoverLink = link;
      this.outlineHover(scene, link);
      this.showTip(scene, link);
    }
    this.placeTip(at);
  }

  // ---- Table comment popup ----------------------------------------------

  /** Pop up the comment of the Table under the pointer, once it rests there. */
  private popupAt(e: MouseEvent, scene: Scene | null) {
    if (!this.commentPopups || !scene || !this.deps.api.objectDetails) return this.hidePop();
    const target = e.target as Element | null;
    const id = target?.closest?.(".node")?.getAttribute("data-id") ?? null;
    if (id !== this.popFor) {
      this.hidePop();
      if (!id || scene.nodes.find((n) => n.id === id)?.kind !== "table") return;
      this.popFor = id;
      const at = this.point(e);
      this.popTimer = setTimeout(() => void this.showPop(scene, id, at), COMMENT_POPUP_DELAY_MS);
    } else if (!this.pop.hidden) this.placePop(this.point(e));
  }

  private async showPop(scene: Scene, id: string, at: Point) {
    if (scene !== this.popScene) {
      this.popDetails = new Map(); // comments may have been edited since
      this.popScene = scene;
    }
    let p = this.popDetails.get(id);
    if (!p) {
      p = this.deps.api.objectDetails!(id);
      this.popDetails.set(id, p);
      p.catch(() => this.popDetails.delete(id));
    }
    let comment: string | null;
    try {
      comment = (await p).comment;
    } catch {
      return;
    }
    // the pointer moved on, or the scene changed, while the core answered
    if (this.popFor !== id || this.deps.scene() !== scene || !comment?.trim()) return;
    await showMarkdown(this.pop, comment);
    if (this.popFor !== id) return;
    this.pop.hidden = false;
    this.placePop(this.lastPointer ?? at);
  }

  private placePop(at: Point) {
    this.lastPointer = at;
    if (this.pop.hidden) return;
    const left = this.controls.offsetWidth;
    const w = this.wrap.clientWidth - left;
    const h = this.wrap.clientHeight;
    const pw = this.pop.offsetWidth;
    const ph = this.pop.offsetHeight;
    const x = left + (at.x + 16 + pw > w ? Math.max(0, at.x - 16 - pw) : at.x + 16);
    const y = at.y + 18 + ph > h ? Math.max(0, at.y - 18 - ph) : at.y + 18;
    this.pop.style.left = `${x}px`;
    this.pop.style.top = `${y}px`;
  }

  private hidePop() {
    clearTimeout(this.popTimer);
    this.popFor = null;
    if (!this.pop.hidden) this.pop.hidden = true;
  }

  private outlineHover(scene: Scene, link: SceneLink) {
    this.hoverEl?.remove();
    this.hoverEl = null;
    const route = routerFor(scene).route(link);
    if (!route) return;
    const tmp = document.createElementNS(SVG_NS, "g");
    tmp.innerHTML = linkSvg(link, route, this.viewport.scale, (t) => t.replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`));
    const el = tmp.firstElementChild as SVGElement;
    el.setAttribute("class", `link hover ${link.kind}`);
    this.world.appendChild(el);
    this.hoverEl = el;
  }

  private showTip(scene: Scene, link: SceneLink) {
    const key = `${link.kind}|${link.from}|${link.to}|${link.name}`;
    let p = this.tipDetails.get(key);
    if (!p) {
      p = this.deps.api.linkDetails!(link.from, link.to, link.kind, link.name);
      this.tipDetails.set(key, p);
      // a failed lookup is not cached: the link may be fine on the next try
      p.catch(() => this.tipDetails.delete(key));
    }
    p.then(
      (d) => {
        // the pointer has moved on, or the scene changed, while the core answered
        if (this.hoverLink !== link || this.deps.scene() !== scene) return;
        const text = describeLink(d);
        this.tip.replaceChildren();
        const title = document.createElement("div");
        title.className = "link-tip-title";
        title.textContent = text.title;
        this.tip.appendChild(title);
        for (const l of text.lines) {
          const row = document.createElement("div");
          row.textContent = l;
          this.tip.appendChild(row);
        }
        this.tip.hidden = false;
        this.placeTip(this.lastPointer ?? { x: 0, y: 0 });
      },
      () => {
        if (this.hoverLink === link) this.tip.hidden = true;
      },
    );
  }

  private lastPointer: Point | null = null;

  private placeTip(at: Point) {
    this.lastPointer = at;
    if (this.tip.hidden) return;
    const left = this.controls.offsetWidth; // the pointer is measured from the canvas, right of the rail
    const w = this.wrap.clientWidth - left;
    const h = this.wrap.clientHeight;
    const tw = this.tip.offsetWidth;
    const th = this.tip.offsetHeight;
    // right and below the pointer, flipped when it would leave the canvas
    const x = left + (at.x + 14 + tw > w ? Math.max(0, at.x - 14 - tw) : at.x + 14);
    const y = at.y + 16 + th > h ? Math.max(0, at.y - 16 - th) : at.y + 16;
    this.tip.style.left = `${x}px`;
    this.tip.style.top = `${y}px`;
  }

  private clearHover() {
    if (!this.hoverLink && this.tip.hidden) return;
    this.hoverLink = null;
    this.tip.hidden = true;
    this.hoverEl?.remove();
    this.hoverEl = null;
  }

  /**
   * Show dragged nodes at their targets without asking the core. A Group's
   * contents move with it, and the links of everything that moves follow, so
   * the drag looks the same as the result. The elements are found once per
   * drawing of the scene, not on every pointer move.
   */
  private applyPreview() {
    const g = this.gesture;
    const scene = this.deps.scene();
    if (!g || g.kind !== "node" || !g.preview || !scene) return;
    const { byId, kids } = previewIndex(scene);
    const inside = new Set<string>();
    const shift = new Map<string, Point>();
    for (const [id, pos] of g.preview) {
      const n = byId.get(id);
      if (!n) continue;
      const d = { x: pos.x - n.rel_x, y: pos.y - n.rel_y };
      shift.set(id, d);
      if (n.kind !== "group") continue;
      const todo = [...(kids.get(id) ?? [])];
      for (let c = todo.pop(); c !== undefined; c = todo.pop()) {
        inside.add(c);
        shift.set(c, d);
        todo.push(...(kids.get(c) ?? []));
      }
    }
    if (g.cache?.gen !== this.drawGen) {
      // a Group is two elements (body, title layer) sharing one id
      const nodes = new Map<string, Element[]>();
      for (const e of this.world.querySelectorAll("[data-id]")) {
        const k = e.getAttribute("data-id")!;
        const l = nodes.get(k);
        if (l) l.push(e);
        else nodes.set(k, [e]);
      }
      const byKey = new Map(scene.links.map((l) => [`${l.kind}|${l.from}|${l.to}|${l.name}`, l]));
      const links: Element[] = [];
      const linkObjs: (SceneLink | undefined)[] = [];
      for (const e of this.world.querySelectorAll("g.link[data-from]")) {
        const kind = e.getAttribute("class")!.split(" ")[1];
        const l = byKey.get(`${kind}|${e.getAttribute("data-from")}|${e.getAttribute("data-to")}|${e.getAttribute("data-name")}`);
        // a link follows the boxes it is drawn on (a collapsed Group stands in for its Tables)
        if (l && (shift.has(boxOf(l, "from")) || shift.has(boxOf(l, "to")))) {
          links.push(e);
          linkObjs.push(l);
        }
      }
      g.cache = { gen: this.drawGen, nodes, links, linkObjs };
    }
    for (const [id, d] of shift) {
      // a node that moves with a dragged Group follows the Group, not its own entry
      const own = g.preview.has(id) && !inside.has(id) ? d : (shift.get(id) ?? d);
      for (const el of g.cache.nodes.get(id) ?? []) {
        if (own.x || own.y) el.setAttribute("transform", `translate(${own.x} ${own.y})`);
        else el.removeAttribute("transform");
      }
    }
    // links follow: route them again with the moved boxes
    const router = routerFor(scene);
    const moved = (id: string) => {
      const n = byId.get(id);
      const d = shift.get(id);
      return n && d ? { x: n.x + d.x, y: n.y + d.y, w: n.w, h: n.h } : undefined;
    };
    for (const [i, l] of g.cache.links.entries()) {
      const link = g.cache.linkObjs[i];
      const route = link && router.routeMoved(link, moved);
      if (!link || !route) continue;
      const marks = endMarks(route, link.cardinality, markSize(this.viewport.scale));
      const [line, mark] = l.children;
      line.setAttribute("d", roundedPath(route.points, cornerRadius(this.viewport.scale)));
      mark.setAttribute("d", marks.parent + marks.child);
    }
  }

  /** Drop the drag: nothing was sent, so only the preview has to go. */
  private cancelDrag() {
    if (this.gesture?.kind !== "node") return;
    this.gesture = null;
    this.clearOverlay();
    this.redraw();
  }

  /**
   * The drag ended: one command, for the final position and (when released
   * over another Group) the new Group. A refusal shows its reason and the
   * preview snaps back.
   */
  private async finishDrag(g: NodeGesture, at: Point): Promise<void> {
    const hooks = this.deps.gestures;
    const positions = this.dragPositions(g, at);
    const list = [...positions].map(([id, p]) => ({ id, x: p.x, y: p.y }));
    const to = this.dropTargetFor(g, at);
    const drop = to !== undefined && g.movers.some((m) => m.parent !== to);
    const moved = g.movers.some((m) => {
      const p = positions.get(m.id)!;
      return p.x !== m.startRel.x || p.y !== m.startRel.y;
    });
    if (!drop && !moved) {
      this.redraw(); // back where it was
      return;
    }
    const command =
      drop && hooks
        ? hooks.api.dropIntoGroup(list, to as string | null)
        : list.length > 1 && hooks
          ? hooks.api.moveNodes(list, false)
          : this.deps.api.moveNode(list[0].id, list[0].x, list[0].y, false);
    const ok = await this.deps.run(command);
    await this.deps.run(this.deps.api.endDrag());
    if (ok === false) this.redraw();
  }

  private onUp(e: MouseEvent) {
    const g = this.gesture;
    this.gesture = null;
    this.svg.classList.remove("panning");
    this.clearOverlay();
    if (!g) return;
    const now = this.point(e);
    const hooks = this.deps.gestures;
    if (g.kind === "node" && g.moved) {
      void this.finishDrag(g, now);
      return;
    }
    if (g.kind === "field" && g.moved && hooks) {
      this.dropField(g, now);
      return;
    }
    if (g.kind === "marquee" && g.moved) {
      const scene = this.deps.scene();
      if (!scene) return;
      const hit = marqueeIds(scene, toWorld(this.viewport, g.from), toWorld(this.viewport, now));
      this.setSelection([...new Set([...this.selection, ...hit])]);
      return;
    }
    if (g.moved) return;
    if (g.kind === "click" && g.mode === "place") {
      this.place(toWorld(this.viewport, now));
      return;
    }
    if (g.kind === "click" && g.mode === "toggle" && g.id) {
      const next = new Set(this.selection);
      if (!next.delete(g.id)) next.add(g.id);
      this.setSelection([...next]);
      return;
    }
    if (g.kind === "marquee") return;
    void e;
    const id = g.kind === "field" ? g.table : this.clickTarget;
    this.setSelection(id ? [id] : []);
  }

  // ---- selection --------------------------------------------------------

  /** Every selected node's Id (a Group's Tables are not included). */
  selectedIds(): string[] {
    return [...this.selection];
  }

  /** Select exactly `ids` and tell the inspector (which shows one node, so `null` for several). */
  setSelection(ids: string[]) {
    this.selection = new Set(ids);
    this.selectedId = ids.length === 1 ? ids[0] : null;
    this.deps.onSelect(this.selectedId);
    this.redraw();
  }

  // ---- gestures ---------------------------------------------------------

  private drawOverlay(tag: "line" | "rect", cls: string, attrs: Record<string, number>) {
    if (!this.overlay || this.overlay.tagName !== tag) {
      this.overlay?.remove();
      this.overlay = document.createElementNS(SVG_NS, tag);
      this.svg.appendChild(this.overlay);
    }
    this.overlay.setAttribute("class", cls);
    for (const [k, v] of Object.entries(attrs)) this.overlay.setAttribute(k, String(v));
  }

  private clearOverlay() {
    this.overlay?.remove();
    this.overlay = null;
    this.markTarget(null, "");
  }

  private markTarget(id: string | null, cls: string) {
    this.highlighted?.classList.remove("drop-target", "fk-target");
    this.highlighted = null;
    if (!id) return;
    const el = this.world.querySelector(`[data-id="${id.replace(/["\\]/g, "\\$&")}"]`);
    el?.classList.add(cls);
    this.highlighted = el;
  }

  /** The topmost Object (not Group) under a world point. */
  private tableAt(p: Point) {
    const nodes = this.deps.scene()?.nodes ?? [];
    for (let i = nodes.length - 1; i >= 0; i--) {
      const n = nodes[i];
      if (n.kind !== "group" && p.x >= n.x && p.x <= n.x + n.w && p.y >= n.y && p.y <= n.y + n.h) return n;
    }
    return null;
  }

  /** A Field was released: open the foreign key dialog, or say what to do instead. */
  private dropField(g: FieldGesture, at: Point) {
    const hooks = this.deps.gestures!;
    const world = toWorld(this.viewport, at);
    const t = this.tableAt(world);
    if (!t || t.kind !== "table" || t.id === g.table) {
      hooks.say("Drop the Field on another Table to add a foreign key.", true);
      return;
    }
    const rows = this.fields.get(t.id);
    const row = rows ? fieldRowAt(t, world.y, rows.length) : null;
    hooks.foreignKey({ table: g.table, field: g.field }, { table: t.id, field: row === null ? null : rows![row].id });
  }

  /** Create a Table or Group where the user clicked, inside the Group under that point. */
  private place(world: Point, kind: "table" | "group" = this.placing ?? "table") {
    const hooks = this.deps.gestures;
    const scene = this.deps.scene();
    if (!hooks || !scene) return;
    this.placing = null;
    this.svg.classList.remove("placing");
    const parent = deepestGroupAt(scene, world, new Set());
    const anchor = scene.nodes.find((n) => n.id === parent);
    const x = Math.round(world.x - (anchor?.anchor_x ?? 0));
    const y = Math.round(world.y - (anchor?.anchor_y ?? 0));
    const created =
      kind === "group" ? hooks.api.addGroupAt(null, parent, x, y) : hooks.api.addTableAt(parent, x, y);
    void this.deps.run(
      created.then((ev) => {
        const id = ev.changed_ids[0];
        if (id) this.setSelection([id]);
      }),
    );
  }

  private startPlacing(kind: "table" | "group") {
    this.placing = kind;
    this.svg.classList.add("placing");
    this.deps.gestures?.say(`Click the canvas to place the new ${kind}. Escape cancels.`);
  }

  private onKey(e: KeyboardEvent) {
    if ((e.target as Element | null)?.closest?.("input, textarea, select")) return;
    const hooks = this.deps.gestures;
    if (e.key === "Escape") {
      if (this.gesture?.kind === "node") this.cancelDrag();
      else if (this.placing) {
        this.placing = null;
        this.svg.classList.remove("placing");
      } else if (this.selection.size > 0) this.setSelection([]);
    } else if ((e.key === "Delete" || e.key === "Backspace") && hooks && this.selection.size > 0) {
      e.preventDefault();
      hooks.bulk.remove([...this.selection]);
    }
  }

  private onDouble(e: MouseEvent) {
    const el = (e.target as Element).closest?.("[data-id]");
    const id = el?.getAttribute("data-id");
    const n = id ? this.deps.scene()?.nodes.find((n) => n.id === id) : undefined;
    const hooks = this.deps.gestures;
    const onHeader = (e.target as Element).getAttribute("data-part") === "header";
    if (hooks && (!n || (n.kind === "group" && !n.collapsed && !onHeader))) {
      // empty space or a Group's body: a new Table right there
      this.place(toWorld(this.viewport, this.point(e)), "table");
      return;
    }
    if (!n || n.kind !== "group") return;
    if (onHeader || n.collapsed) void this.deps.run(this.deps.api.setCollapsed(n.id, !n.collapsed));
  }
}
