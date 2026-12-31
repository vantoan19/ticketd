/**
 * The view onto the canvas: a canvas point `p` is drawn at `p * z + (x, y)`.
 * Distances are those of canvas v9.
 */
import type { PlacedTitle, Rect } from "./arrange";

export type View = { x: number; y: number; z: number };
export type Size = { width: number; height: number };
type Point = { x: number; y: number };

export const MIN_ZOOM = 0.02;
export const MAX_ZOOM = 4;
/** Below this width the field at the bottom takes two lines. */
const TIGHT = 760;
const SLIM = 520;
/** How far a screen's edge stays inside the window while you move. */
const KEPT = 120;
const BOTTOM = 80;
/** A title's room above the first row. */
const TITLE = { width: 200, height: 120 };

const clamp = (low: number, high: number, value: number) =>
  Math.min(high, Math.max(low, value));

/** The view that shows a rectangle in the room the field at the bottom leaves free. */
export function showRect(rect: Rect, size: Size, max = 1): View {
  const pad =
    size.width < SLIM
      ? { x: 20, top: 44, bottom: 72 }
      : { x: 40, top: 40, bottom: size.width < TIGHT ? 144 : 108 };
  const width = size.width - pad.x * 2;
  const height = size.height - pad.top - pad.bottom;
  const z = clamp(
    MIN_ZOOM,
    max,
    Math.min(width / rect.width, height / rect.height),
  );
  return {
    z,
    x: pad.x + (width - rect.width * z) / 2 - rect.x * z,
    y: pad.top + (height - rect.height * z) / 2 - rect.y * z,
  };
}

export const openView = (screen: Rect, size: Size) => showRect(screen, size);

/** From here on a screen is big enough to read, and you can be at it. */
export function openZoom(screens: readonly Rect[], size: Size) {
  const first = screens[0];
  if (!first) return 0.5;
  return Math.min(0.5, openView(first, size).z - 0.01);
}

export function fitAll(
  screens: readonly Rect[],
  titles: readonly PlacedTitle[],
  size: Size,
): View {
  const rects = [
    ...screens,
    ...titles.map(({ x, y }) => ({ x, y: y - TITLE.height, ...TITLE })),
  ];
  if (!rects.length)
    return showRect({ x: 0, y: 0, width: 1200, height: 800 }, size);
  const left = Math.min(...rects.map((r) => r.x));
  const top = Math.min(...rects.map((r) => r.y));
  return showRect(
    {
      x: left,
      y: top,
      width: Math.max(...rects.map((r) => r.x + r.width)) - left,
      height: Math.max(...rects.map((r) => r.y + r.height)) - top,
    },
    size,
    // Seeing everything never counts as being at one screen.
    openZoom(screens, size) - 0.01,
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
