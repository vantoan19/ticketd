import type { Note } from "./api";

/** Where the canvas looks: a canvas point p shows at x + p.x * z. */
export type View = { x: number; y: number; z: number };
export type Size = { w: number; h: number };
export type Box = { x: number; y: number; w: number; h: number };

export const ZOOM = { min: 0.25, max: 2, step: 1.25 };

/** A note's height before it has been drawn: close enough to cull and frame by. */
export function estimatedHeight(note: Note) {
  const perLine = Math.max(1, Math.floor((note.width - 28) / 6.9));
  let lines = 0;
  let pictures = 0;
  for (const line of note.body.split("\n")) {
    if (/^\s*!\[.*\)\s*$/.test(line)) pictures++;
    else if (line.trim())
      lines += Math.max(1, Math.ceil(line.length / perLine));
  }
  // A line of tag chips and the space above it.
  const tags = note.tags?.length ? 28 : 0;
  const author = note.author ? 30 : 0;
  return (lines ? 24 + lines * 20 : 0) + pictures * 150 + tags + author;
}

export function bounds(boxes: readonly Box[]): Box {
  const x = Math.min(...boxes.map((box) => box.x));
  const y = Math.min(...boxes.map((box) => box.y));
  return {
    x,
    y,
    w: Math.max(...boxes.map((box) => box.x + box.w)) - x,
    h: Math.max(...boxes.map((box) => box.y + box.h)) - y,
  };
}

/** Everything on the board at 100% at most, between the tools and the field. */
export function fitView(boxes: readonly Box[], size: Size): View {
  if (!boxes.length) return { x: 0, y: 0, z: 1 };
  const all = bounds(boxes);
  const z = Math.max(
    ZOOM.min,
    Math.min(1, (size.w - 80) / all.w, (size.h - 96) / all.h),
  );
  return {
    x: Math.round((size.w + 44 - all.w * z) / 2 - all.x * z),
    y: Math.round((size.h - 64 - all.h * z) / 2 - all.y * z),
    z,
  };
}

/**
 * The view that brings `boxes` into sight, or the same view when they already
 * are: just far enough for a note you added (`near`), to the middle for one you
 * went looking for.
 */
export function revealView(
  boxes: readonly Box[],
  view: View,
  size: Size,
  near = false,
): View {
  if (!boxes.length) return view;
  const all = bounds(boxes);
  const left = all.x * view.z + view.x;
  const top = all.y * view.z + view.y;
  const right = left + all.w * view.z;
  const low = top + all.h * view.z;
  if (left >= 56 && top >= 12 && right <= size.w - 12 && low <= size.h - 76)
    return view;
  const by = (from: number, to: number, min: number, max: number) =>
    from < min ? min - from : to > max ? Math.max(max - to, min - from) : 0;
  return near
    ? {
        x: view.x + by(left, right, 84, size.w - 16),
        y: view.y + by(top, low, 60, size.h - 92),
        z: view.z,
      }
    : {
        x: Math.round((size.w + 44) / 2 - (all.x + all.w / 2) * view.z),
        y: Math.round((size.h - 64) / 2 - (all.y + all.h / 2) * view.z),
        z: view.z,
      };
}

/** Zoom about a point of the canvas element, the middle by default. */
export function zoomView(
  view: View,
  z: number,
  size: Size,
  at = { x: size.w / 2, y: size.h / 2 },
): View {
  const next = Math.min(ZOOM.max, Math.max(ZOOM.min, z));
  return {
    x: at.x - ((at.x - view.x) * next) / view.z,
    y: at.y - ((at.y - view.y) * next) / view.z,
    z: next,
  };
}

/** Rows first, then left to right: the order Tab goes through notes. */
export function readingOrder(notes: readonly Note[]) {
  return [...notes].sort(
    (a, b) => Math.round((a.y - b.y) / 40) || a.x - b.x || a.y - b.y,
  );
}

/** How close an edge settles onto a neighbour's while notes are dragged. */
const SNAP = 5;

/**
 * Where dragged notes go: as moved, but the first one's left and top edges
 * settle onto a neighbour's, and the others keep their distance from it.
 */
export function snapped(
  moved: readonly { id: string; x: number; y: number }[],
  notes: readonly Note[],
) {
  const [first] = moved;
  if (!first) return [];
  const ids = new Set(moved.map((item) => item.id));
  const near = notes.filter((note) => !ids.has(note.id));
  const x = near.find((note) => Math.abs(note.x - first.x) < SNAP)?.x;
  const y = near.find((note) => Math.abs(note.y - first.y) < SNAP)?.y;
  const dx = x === undefined ? 0 : x - first.x;
  const dy = y === undefined ? 0 : y - first.y;
  return moved.map((item) => ({
    id: item.id,
    x: Math.round(item.x + dx),
    y: Math.round(item.y + dy),
  }));
}
