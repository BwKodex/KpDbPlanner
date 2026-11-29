// Semantic zoom: how much to draw at a given scale (screen px per world unit).
// Thresholds come from the canvas-at-scale prototype, where they kept the
// 5,000-Table Project readable and fast: Group boxes always, Table boxes from
// 0.07, names from 0.22, Fields from 0.55, links from 0.15.

export type DetailLevel = "groups" | "boxes" | "names" | "fields";

export const LEVEL_THRESHOLDS = {
  boxes: 0.07,
  names: 0.22,
  fields: 0.55,
  links: 0.15,
} as const;

/** A collapsed Group's tile shows its counts and preview from this zoom. */
export const TILE_DETAIL_MIN_ZOOM = 0.45;

/** Anything smaller than this on screen (px) is not worth a DOM node. */
export const MIN_BOX_PX = 2;

export function detailLevel(scale: number): DetailLevel {
  if (scale >= LEVEL_THRESHOLDS.fields) return "fields";
  if (scale >= LEVEL_THRESHOLDS.names) return "names";
  if (scale >= LEVEL_THRESHOLDS.boxes) return "boxes";
  return "groups";
}

export function linksVisible(scale: number): boolean {
  return scale >= LEVEL_THRESHOLDS.links;
}
