// Pan and zoom of the canvas. screen = world * scale + (tx, ty).
// View state only: nothing here knows about the Project.

export interface Viewport {
  scale: number;
  tx: number;
  ty: number;
}
export interface Point {
  x: number;
  y: number;
}
export interface Bounds {
  x: number;
  y: number;
  w: number;
  h: number;
}

export const MIN_ZOOM = 0.02;
export const MAX_ZOOM = 8;

export function initialViewport(): Viewport {
  return { scale: 1, tx: 0, ty: 0 };
}

const clamp = (s: number) => Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, s));

export function toWorld(v: Viewport, p: Point): Point {
  return { x: (p.x - v.tx) / v.scale, y: (p.y - v.ty) / v.scale };
}

export function toScreen(v: Viewport, p: Point): Point {
  return { x: p.x * v.scale + v.tx, y: p.y * v.scale + v.ty };
}

export function panBy(v: Viewport, dx: number, dy: number): Viewport {
  return { ...v, tx: v.tx + dx, ty: v.ty + dy };
}

/** Multiply the zoom by `factor`, keeping the world point under `at` (screen pixels) fixed. */
export function zoomAt(v: Viewport, at: Point, factor: number): Viewport {
  const scale = clamp(v.scale * factor);
  const world = toWorld(v, at);
  return { scale, tx: at.x - world.x * scale, ty: at.y - world.y * scale };
}

/** The viewport that shows `bounds` centred in a window, with `margin` pixels around. */
export function fitBounds(
  bounds: Bounds | null,
  window: { w: number; h: number },
  margin: number,
): Viewport {
  if (!bounds || bounds.w <= 0 || bounds.h <= 0) return initialViewport();
  const scale = clamp(
    Math.min((window.w - 2 * margin) / bounds.w, (window.h - 2 * margin) / bounds.h),
  );
  return {
    scale,
    tx: window.w / 2 - (bounds.x + bounds.w / 2) * scale,
    ty: window.h / 2 - (bounds.y + bounds.h / 2) * scale,
  };
}
