// A print job worked out before anything is drawn: how many pages, which
// tiles, and what to warn the user about. Cheap enough to recompute on every
// change in the dialog (one pass over the scope's nodes).
import type { PrintScope } from "./scope";
import {
  DEFAULT_OVERLAP,
  numberPages,
  pageLayout,
  smallestTextPt,
  TARGET_PT,
  tileGrid,
  type Orientation,
  type PageLayout,
  type PageNumbering,
  type Paper,
  type TileGrid,
} from "./tiling";

/** More pages than this earns a warning. */
export const WARN_PAGES = 50;

import type { ThemeName } from "../generated/ThemeName";

/** `greyscale` is the light page with every colour turned to grey, for a black-and-white printer. */
export type PrintTheme = "light" | "greyscale" | "dark";

/** The canvas theme whose scene a print theme is drawn from (the core mixes node colours per theme). */
export function sceneTheme(theme: PrintTheme): ThemeName {
  return theme === "dark" ? "dark" : "light";
}

export interface PrintOptions {
  paper: Paper;
  orientation: Orientation;
  /** Paper px per world unit. */
  scale: number;
  /** `light` is the print default; `greyscale` is for black-and-white printers; `dark` prints what the screen shows. */
  theme: PrintTheme;
  overlap?: number;
}

export interface PrintWarning {
  /** Diagnostic code (KP1710-KP1729 are reserved for printing). */
  code: "KP1710" | "KP1711" | "KP1712";
  message: string;
}

export interface PrintPlan {
  layout: PageLayout;
  overlap: number;
  grid: TileGrid;
  numbering: PageNumbering;
  /** Overview page plus every numbered tile. */
  pageCount: number;
  warnings: PrintWarning[];
}

export function planPrint(scope: PrintScope, o: PrintOptions): PrintPlan {
  const layout = pageLayout(o.paper, o.orientation);
  const overlap = o.overlap ?? DEFAULT_OVERLAP;
  const grid = tileGrid({ bounds: scope.bounds, scale: o.scale, content: layout.content, overlap });
  const numbering = numberPages(grid, scope.scene.nodes);
  const pageCount = 1 + numbering.pages.length;
  const warnings: PrintWarning[] = [];
  if (pageCount > WARN_PAGES) {
    warnings.push({
      code: "KP1710",
      message: `${pageCount} pages is a lot of paper. Print one Group, or lower the scale, to get fewer.`,
    });
  }
  const pt = smallestTextPt(o.scale);
  if (pt < TARGET_PT) {
    warnings.push({
      code: "KP1711",
      message: `The smallest text prints at ${pt.toFixed(1)} pt, under ${TARGET_PT} pt. Use the suggested scale for readable text.`,
    });
  }
  if (o.theme === "dark") {
    warnings.push({
      code: "KP1712",
      message: "A dark theme uses a lot of ink, and the print dialog may drop backgrounds unless background graphics are on.",
    });
  }
  return { layout, overlap, grid, numbering, pageCount, warnings };
}
