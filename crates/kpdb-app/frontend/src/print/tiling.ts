// The maths of tiled printing, with no DOM and no core: paper sizes, how a
// diagram of a given size is cut into overlapping pages at a fixed scale,
// which pages are worth printing, and the scale that makes the smallest
// printed text 10 pt. Everything is in CSS px (96 per inch, so 1 px = 0.75 pt)
// on paper, and in world units on the canvas; `scale` is paper px per world
// unit, exactly as on screen.

import { detailLevel, LEVEL_THRESHOLDS } from "../canvas/lod";

export type Paper = "A4" | "A3" | "Letter";
export type Orientation = "portrait" | "landscape";

export interface Size {
  w: number;
  h: number;
}
export interface Rect extends Size {
  x: number;
  y: number;
}

const MM = 96 / 25.4;
const PAPER_MM: Record<Paper, Size> = {
  A4: { w: 210, h: 297 },
  A3: { w: 297, h: 420 },
  Letter: { w: 215.9, h: 279.4 },
};

/** Paper margin around the drawing area, px. */
export const MARGIN = 38; // 10 mm
/** The band under the drawing area that holds the footer, px. */
export const FOOTER_H = 30;
/** How far neighbouring pages overlap on paper, px (12 mm). */
export const DEFAULT_OVERLAP = 45;

export interface PageLayout {
  page: Size;
  /** Where the diagram is drawn. */
  content: Rect;
  /** Where the row, column and page number are written. */
  footer: Rect;
}

export function pageLayout(paper: Paper, orientation: Orientation): PageLayout {
  const mm = PAPER_MM[paper];
  const w = Math.round(mm.w * MM);
  const h = Math.round(mm.h * MM);
  const page = orientation === "portrait" ? { w, h } : { w: h, h: w };
  const content = {
    x: MARGIN,
    y: MARGIN,
    w: page.w - 2 * MARGIN,
    h: page.h - 2 * MARGIN - FOOTER_H,
  };
  const footer = { x: MARGIN, y: content.y + content.h, w: content.w, h: FOOTER_H };
  return { page, content, footer };
}

export interface Tile extends Rect {
  col: number;
  row: number;
}

export interface TileGrid {
  cols: number;
  rows: number;
  /** Row-major, `rows * cols` tiles, in world units. */
  tiles: Tile[];
}

export interface TileInput {
  /** The diagram's extent, world units. */
  bounds: Rect;
  scale: number;
  /** The drawing area of one page, paper px. */
  content: Size;
  /** Neighbouring pages share this much, paper px. */
  overlap: number;
}

// ---- text size ----------------------------------------------------------

/** What a readable printout can show: Group titles with Table boxes, or
 *  Tables with their Field rows. A print draws what the canvas would draw at
 *  the same scale (lod.ts), so the two agree. */
export type PrintDetail = "boxes" | "fields";

// Font sizes in world units as drawn by canvas/draw.ts, and the screen-px
// size Group titles keep (canvas/title.ts: CORNER_PX).
const NAME_SIZE = 13;
const FIELD_TYPE_SIZE = 10;
const GROUP_TITLE_PX = 14;
const PT_PER_PX = 0.75;
export const TARGET_PT = 10;

/** The smallest text on a page printed at `scale`, in points. */
export function smallestTextPt(scale: number): number {
  const level = detailLevel(scale);
  const px =
    level === "names" ? NAME_SIZE * scale : level === "fields" ? FIELD_TYPE_SIZE * scale : GROUP_TITLE_PX;
  return Math.min(px, GROUP_TITLE_PX) * PT_PER_PX;
}

/** The lowest scale (to 0.01) at which `detail` is drawn and nothing is
 *  printed smaller than 10 pt. */
export function suggestedScale(detail: PrintDetail): number {
  if (detail === "boxes") return LEVEL_THRESHOLDS.boxes;
  // round up so the text is never a hair under 10 pt. (A names-only scale
  // would need 103%, which is already past where Fields appear, so there is
  // no names-only suggestion: names alone print under 10 pt.)
  return Math.max(Math.ceil((TARGET_PT / PT_PER_PX / FIELD_TYPE_SIZE) * 100 - 1e-9) / 100, LEVEL_THRESHOLDS.fields);
}

const EPS = 1e-6;

export function tileGrid({ bounds, scale, content, overlap }: TileInput): TileGrid {
  const tw = content.w / scale;
  const th = content.h / scale;
  const ox = overlap / scale;
  const stepX = tw - ox;
  const stepY = th - ox;
  const count = (extent: number, tile: number, step: number) =>
    extent <= tile + EPS ? 1 : 1 + Math.ceil((extent - tile) / step - EPS);
  const cols = count(bounds.w, tw, stepX);
  const rows = count(bounds.h, th, stepY);
  const tiles: Tile[] = [];
  for (let row = 0; row < rows; row++) {
    for (let col = 0; col < cols; col++) {
      tiles.push({ col, row, x: bounds.x + col * stepX, y: bounds.y + row * stepY, w: tw, h: th });
    }
  }
  return { cols, rows, tiles };
}
