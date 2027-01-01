/**
 * The view onto the canvas: a canvas point `p` is drawn at `p * z + (x, y)`.
 */
import type { PlacedTitle, Rect } from "./arrange";

export type View = { x: number; y: number; z: number };
export type Size = {
  width: number;
  height: number;
  /** Beside a Chat the Chat's box takes the words, so only a line stands here. */
  besideChat?: boolean;
  /** With the conversation open the field stands at its end. */
  talking?: boolean;
  /** A notice stands at the top, which a page's title keeps clear of. */
  noticed?: boolean;
};
type Point = { x: number; y: number };

export const MIN_ZOOM = 0.02;
export const MAX_ZOOM = 4;
/** Below this width the field at the bottom takes two lines. */
export const TIGHT = 760;
/** How far a screen's edge stays inside the window while you move. */
const KEPT = 120;
const BOTTOM = 80;
/** How much of the screen beside the open one stays in the window. */
const PEEK = 24;
/** What the panel at the right takes of the canvas: its width and margins. */
export const PANEL_ROOM = 310;
/** A title's room above the first row. */
const TITLE = { width: 200, height: 120 };

/** Where everything starts under a notice: its 74px, and a title's reach. */
const NOTICED_TOP = 112;

/** The margin around a Design shown as a picture, such as beside the list. */
const PICTURE = { x: 40, top: 40, bottom: 40 };

const clamp = (low: number, high: number, value: number) =>
  Math.min(high, Math.max(low, value));

type Beside = { left?: number | undefined; right?: number | undefined };

const padding = (size: Size) =>
  size.besideChat
    ? { x: 20, top: 44, bottom: 72 }
    : size.talking
      ? { x: 40, top: 44, bottom: 76 }
      : { x: 40, top: 40, bottom: size.width < TIGHT ? 144 : 108 };

/**
 * The view that shows a rectangle in the room the field at the bottom leaves
 * free. `beside` is how far away something stands at each side whose edge must
 * stay in the window.
 */
export function showRect(
  rect: Rect,
  size: Size,
  max = 1,
  beside: Beside = {},
  pad = padding(size),
): View {
  // Beside a conversation the selected screen gets the full space inside
  // its margins. The standalone canvas can also show neighbouring edges.
  const { left, right }: Beside = size.besideChat || size.talking ? {} : beside;
  const edge = (gap: number | undefined) => (gap === undefined ? pad.x : PEEK);
  const height = size.height - pad.top - pad.bottom;
  const z = clamp(
    MIN_ZOOM,
    max,
    Math.min(
      (size.width - edge(left) - edge(right)) /
        (rect.width + (left ?? 0) + (right ?? 0)),
      height / rect.height,
    ),
  );
  const drawn = rect.width * z;
  const atLeast = edge(left) + (left ?? 0) * z;
  const atMost = size.width - edge(right) - (right ?? 0) * z - drawn;
  return {
    z,
    x: clamp(atLeast, atMost, (size.width - drawn) / 2) - rect.x * z,
    y: pad.top + (height - rect.height * z) / 2 - rect.y * z,
  };
}

/** How far the nearest screen in the same row stands at each side. */
function neighbors(screen: Rect, screens: readonly Rect[]) {
  let left: number | undefined;
  let right: number | undefined;
  for (const other of screens) {
    if (
      other.y >= screen.y + screen.height ||
      other.y + other.height <= screen.y
    )
      continue;
    const before = screen.x - (other.x + other.width);
    const after = other.x - (screen.x + screen.width);
    if (before >= 0) left = Math.min(left ?? before, before);
    if (after >= 0) right = Math.min(right ?? after, after);
  }
  return { left, right };
}

/**
 * A screen whole, with the edges of the ones beside it, and out from under a
 * `panel` at the right.
 */
export function openView(
  screen: Rect,
  size: Size,
  screens: readonly Rect[] = [],
  panel = 0,
) {
  const beside = neighbors(screen, screens);
  const view = showRect(screen, size, 1, beside);
  const covered = view.x + (screen.x + screen.width) * view.z;
  return panel && covered > size.width - panel
    ? showRect(screen, { ...size, width: size.width - panel }, 1, beside)
    : view;
}

/** From here on a screen is big enough to read, and you can be at it. */
export function openZoom(screens: readonly Rect[], size: Size) {
  const first = screens[0];
  if (!first) return 0.5;
  // A screen in the middle of a row opens smallest: it has both neighbors.
  const { right } = neighbors(first, screens);
  const least = showRect(first, size, 1, {
    ...(right !== undefined && { left: right, right }),
  }).z;
  return Math.min(0.5, least - 0.01);
}

export function fitAll(
  screens: readonly Rect[],
  titles: readonly PlacedTitle[],
  size: Size,
  /** The room a panel at the right takes, which no screen may lie under. */
  panel = 0,
  notes: readonly Rect[] = [],
  /** A picture of the canvas, with nothing over its bottom edge. */
  still = false,
): View {
  const rects = [
    ...screens,
    ...notes,
    ...titles.map(({ x, y }) => ({ x, y: y - TITLE.height, ...TITLE })),
  ];
  if (!rects.length)
    return showRect({ x: 0, y: 0, width: 1200, height: 800 }, size);
  const pad = (room: Size) =>
    still
      ? PICTURE
      : { ...padding(room), ...(room.noticed && { top: NOTICED_TOP }) };
  const left = Math.min(...rects.map((r) => r.x));
  const top = Math.min(...rects.map((r) => r.y));
  const all = {
    x: left,
    y: top,
    width: Math.max(...rects.map((r) => r.x + r.width)) - left,
    height: Math.max(...rects.map((r) => r.y + r.height)) - top,
  };
  // Seeing everything never counts as being at one screen.
  const max = openZoom(screens, size) - 0.01;
  const view = showRect(all, size, max, {}, pad(size));
  const covered = screens.some(
    (s) => view.x + (s.x + s.width) * view.z > size.width - panel,
  );
  const besidePanel = { ...size, width: size.width - panel };
  return panel && covered
    ? showRect(all, besidePanel, max, {}, pad(besidePanel))
    : view;
}

/** The canvas point in the middle of the window, and the zoom. */
export type Middle = { x: number; y: number; z: number };

export const middleOf = ({ x, y, z }: View, size: Size): Middle => ({
  x: (size.width / 2 - x) / z,
  y: (size.height / 2 - y) / z,
  z,
});

/** The view with that point in the middle, moved back if no screen is in sight. */
export function viewOf(
  { x, y, z }: Middle,
  size: Size,
  screens: readonly Rect[],
): View {
  const zoom = clamp(MIN_ZOOM, MAX_ZOOM, z);
  return keepInSight(
    { x: size.width / 2 - x * zoom, y: size.height / 2 - y * zoom, z: zoom },
    screens,
    size,
  );
}

/** Moves the view back until some screen is in sight. */
export function keepInSight(
  { x, y, z }: View,
  screens: readonly Rect[],
  size: Size,
): View {
  const inside = (near: number, far: number, end: number) =>
    far < KEPT ? KEPT - far : near > end - KEPT ? end - KEPT - near : 0;
  let best: [number, number] | null = null;
  for (const s of screens) {
    const way: [number, number] = [
      inside(x + s.x * z, x + (s.x + s.width) * z, size.width),
      inside(y + s.y * z, y + (s.y + s.height) * z, size.height - BOTTOM),
    ];
    if (!best || Math.hypot(...way) < Math.hypot(...best)) best = way;
  }
  return { x: x + (best?.[0] ?? 0), y: y + (best?.[1] ?? 0), z };
}

/** Zooms so that the canvas point under `point` stays under it. */
export function zoomTo(
  view: View,
  point: Point,
  factor: number,
  screens: readonly Rect[],
  size: Size,
): View {
  const z = clamp(MIN_ZOOM, MAX_ZOOM, view.z * factor);
  const k = z / view.z;
  return keepInSight(
    {
      x: point.x - (point.x - view.x) * k,
      y: point.y - (point.y - view.y) * k,
      z,
    },
    screens,
    size,
  );
}

/** The screen you are at: big enough to read, and in the middle. */
export function located(
  view: View,
  screens: readonly (Rect & { id: string })[],
  size: Size,
) {
  if (view.z < openZoom(screens, size)) return null;
  const x = (size.width / 2 - view.x) / view.z;
  const y = ((size.height - BOTTOM) / 2 - view.y) / view.z;
  let found: string | null = null;
  let nearest = 160;
  for (const s of screens) {
    const off = Math.hypot(
      Math.max(s.x - x, 0, x - s.x - s.width),
      Math.max(s.y - y, 0, y - s.y - s.height),
    );
    if (off < nearest) {
      nearest = off;
      found = s.id;
    }
  }
  return found;
}

/** The screens within `margin` windows of the window, in their given order. */
export function visible(
  { x, y, z }: View,
  screens: readonly (Rect & { id: string })[],
  size: Size,
  margin: number,
) {
  const mx = size.width * margin;
  const my = size.height * margin;
  return new Set(
    screens
      .filter(
        (s) =>
          x + (s.x + s.width) * z > -mx &&
          x + s.x * z < size.width + mx &&
          y + (s.y + s.height) * z > -my &&
          y + s.y * z < size.height + my,
      )
      .map((s) => s.id),
  );
}

/** A zoom around the one point both views share, so nothing swings on the way. */
export function between(a: View, b: View, at: number): View {
  if (at <= 0) return a;
  if (at >= 1) return b;
  if (Math.abs(b.z / a.z - 1) < 0.002)
    return { x: a.x + (b.x - a.x) * at, y: a.y + (b.y - a.y) * at, z: b.z };
  const z = a.z * (b.z / a.z) ** at;
  const along = (k: "x" | "y") =>
    a[k] + ((b[k] - a[k]) / (a.z - b.z)) * (a.z - z);
  return { x: along("x"), y: along("y"), z };
}
