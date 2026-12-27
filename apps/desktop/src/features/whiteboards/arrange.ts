/* The geometry of groups and connectors, as the design draws them. */
import { bounds, type Box } from "./board-view";

/** A note as drawn: where it lies and the group it is in. */
export type Placed = {
  id: string;
  group?: string | null | undefined;
  box: Box;
};

const round = (value: number) => Math.round(value * 10) / 10;

/**
 * A connector leaves and arrives square to the nearest sides. Where two boxes
 * overlap, it runs straight.
 */
export function wire(a: Box, z: Box) {
  const gapX = Math.max(z.x - (a.x + a.w), a.x - (z.x + z.w));
  const gapY = Math.max(z.y - (a.y + a.h), a.y - (z.y + z.h));
  const middle = (p: number, l: number, q: number, m: number) => {
    const low = Math.max(p, q);
    const high = Math.min(p + l, q + m);
    const shared = (low + high) / 2;
    return high - low > 20 ? [shared, shared] : [p + l / 2, q + m / 2];
  };
  const curve = (points: number[]) => {
    const [x1, y1, cx1, cy1, cx2, cy2, x2, y2] = points.map(round);
    return `M${x1} ${y1}C${cx1} ${cy1} ${cx2} ${cy2} ${x2} ${y2}`;
  };
  const arrow = (points: number[]) => {
    const [x1, y1, x2, y2, x3, y3] = points.map(round);
    return `M${x1} ${y1}L${x2} ${y2}L${x3} ${y3}`;
  };
  if (gapX > gapY) {
    const d = z.x + z.w / 2 > a.x + a.w / 2 ? 1 : -1;
    const x1 = d > 0 ? a.x + a.w : a.x;
    const x2 = (d > 0 ? z.x : z.x + z.w) - d * 4;
    const [y1, y2] = middle(a.y, a.h, z.y, z.h) as [number, number];
    const c = Math.max(14, Math.abs(x2 - x1) / 2);
    return {
      d: curve([x1, y1, x1 + d * c, y1, x2 - d * c, y2, x2, y2]),
      head: arrow([x2 - d * 6, y2 - 5, x2, y2, x2 - d * 6, y2 + 5]),
    };
  }
  const d = z.y + z.h / 2 > a.y + a.h / 2 ? 1 : -1;
  const y1 = d > 0 ? a.y + a.h : a.y;
  const y2 = (d > 0 ? z.y : z.y + z.h) - d * 4;
  const [x1, x2] = middle(a.x, a.w, z.x, z.w) as [number, number];
  const c = Math.max(14, Math.abs(y2 - y1) / 2);
  return {
    d: curve([x1, y1, x1, y1 + d * c, x2, y2 - d * c, x2, y2]),
    head: arrow([x2 - 5, y2 - d * 6, x2, y2, x2 + 5, y2 - d * 6]),
  };
}

/** Each group's box: 8px around its notes and 44px for its name. */
export function wells(notes: readonly Placed[]) {
  const members = new Map<string, Box[]>();
  for (const { group, box } of notes)
    if (group) members.set(group, [...(members.get(group) ?? []), box]);
  return new Map(
    [...members].map(([id, boxes]) => {
      const { x, y, w, h } = bounds(boxes);
      return [id, { x: x - 8, y: y - 44, w: w + 16, h: h + 52 }];
    }),
  );
}

export const inside = (box: Box, x: number, y: number) =>
  x > box.x && x < box.x + box.w && y > box.y && y < box.y + box.h;

/**
 * Where dragged notes were dropped, with the group each now belongs to: a note
 * dropped on a group joins it, and one dragged out leaves. A drag that carries
 * every note of a group moves the group.
 */
export function regroup<T extends { id: string; x?: number; y?: number }>(
  moved: readonly T[],
  notes: readonly Placed[],
): (T & { group?: string })[] {
  const ids = new Set(moved.map((item) => item.id));
  const rest = notes.filter((note) => !ids.has(note.id));
  const others = wells(rest);
  return moved.map((item) => {
    const note = notes.find((note) => note.id === item.id);
    if (!note) return item;
    const x = (item.x ?? note.box.x) + note.box.w / 2;
    const y = (item.y ?? note.box.y) + note.box.h / 2;
    const into = [...others].find(([, box]) => inside(box, x, y))?.[0] ?? "";
    // Every other member is being carried too: the group came along.
    if (!into && note.group && !others.has(note.group)) return item;
    return into === (note.group ?? "") ? item : { ...item, group: into };
  });
}

/** The group that `ids` are every note of: it wears one ring, not one per note. */
export function wholeGroup(
  notes: readonly { id: string; group?: string | null | undefined }[],
  ids: ReadonlySet<string>,
) {
  if (ids.size < 2) return null;
  const group = notes.find((note) => ids.has(note.id))?.group;
  return group &&
    notes.every((note) => (note.group === group) === ids.has(note.id))
    ? group
    : null;
}
