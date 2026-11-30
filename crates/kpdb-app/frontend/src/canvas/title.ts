// Where a Group's title (and its Table-count badge, which is part of the same
// text run) is drawn. Zoomed out, contents are unreadable, so the title is
// large and centred in the box; as the user zooms in it glides to the
// top-left caption position and shrinks to a normal caption size. Pure:
// the same inputs always give the same placement, so the motion is a function
// of the zoom and needs no animation state.

export interface TitleInput {
  rect: { x: number; y: number; w: number; h: number };
  /** Screen px per world unit. */
  scale: number;
  /** The title and badge text as drawn, for estimating its width. */
  text: string;
  /** The Group mostly holds other readable Groups: keep its title at the top. */
  container?: boolean;
}

export interface TitlePlacement {
  /** Left edge of the text run (text-anchor start), in world units. */
  x: number;
  /** Baseline, in world units. */
  y: number;
  /** Font size in world units. */
  size: number;
  /** Estimated width of the run, world units. */
  width: number;
  /** 0 = centred, 1 = top-left. */
  t: number;
}

/** At and below this scale the title is fully centred. */
export const TITLE_CENTRED_BELOW = 0.08;
/** At and above this scale the title is fully top-left. */
export const TITLE_CORNER_ABOVE = 0.4;

const CENTRED_PX = 32;
const CORNER_PX = 14;
const CORNER_MAX_WORLD = 22; // keeps the caption inside the 32-unit header
const CHAR_W = 0.58; // average glyph width as a fraction of the font size

const smoothstep = (x: number) => {
  const c = Math.min(1, Math.max(0, x));
  return c * c * (3 - 2 * c);
};
const lerp = (a: number, b: number, t: number) => a + (b - a) * t;

export function titlePlacement({ rect, scale, text, container }: TitleInput): TitlePlacement {
  const len = Math.max(1, text.length);
  const t = container
    ? 1
    : smoothstep((scale - TITLE_CENTRED_BELOW) / (TITLE_CORNER_ABOVE - TITLE_CENTRED_BELOW));
  const centredSize = Math.min(
    CENTRED_PX / scale,
    (0.9 * rect.w) / (len * CHAR_W),
    rect.h * 0.3,
  );
  const cornerSize = Math.min(CORNER_PX / scale, CORNER_MAX_WORLD);
  const size = lerp(centredSize, cornerSize, t);
  const width = len * CHAR_W * size;
  const cx = lerp(rect.x + rect.w / 2, rect.x + 8 + width / 2, t);
  const baseline = lerp(rect.y + rect.h / 2 + 0.35 * size, rect.y + 4 + 0.85 * size, t);
  return { x: cx - width / 2, y: baseline, size, width, t };
}
