import type { Note } from "./api";

/** Scratchpad's three columns and top row, as the core places new notes. */
const COLUMNS = [84, 348, 612] as const;
const COLUMNS_END = 868;
const GAP = 16;
const TOP = 64;

export type PadSize = "wide" | "mid" | "slim";

/** The pane widths at which three columns fit at full size, then at 85%. */
export const padSize = (width: number): PadSize =>
  width === 0 || width >= 1076 ? "wide" : width >= 907 ? "mid" : "slim";

/** The topmost row: a group's name stands 44px above its notes. */
const topRow = (notes: readonly Note[]) =>
  notes.length
    ? Math.min(...notes.map((note) => note.y - (note.group ? 44 : 0)))
    : TOP;

/**
 * Where Scratchpad's notes lie on its card: the three columns beside the
 * sheet's place, scrolled so the topmost row shows. Notes dragged away from the
 * columns do not move the card.
 */
export function padSeat(
  notes: readonly Note[],
  size: PadSize,
): { x: number; y: number; z: number } {
  const z = { wide: 1, mid: 0.85, slim: 456 / 504 }[size];
  const lane = notes.filter(
    (note) => note.x < COLUMNS_END && note.x + note.width > COLUMNS[0] - GAP,
  );
  const top = topRow(lane);
  // A narrow pane has room for two columns: the last two when the newest note
  // is in the third. `notes` arrive oldest first.
  const from =
    size === "slim" && (lane.at(-1)?.x ?? 0) > COLUMNS[1] + 120
      ? COLUMNS[1]
      : COLUMNS[0];
  return {
    x: Math.round({ wide: 292, mid: 254, slim: 12 }[size] - from * z),
    y: Math.round({ wide: 60, mid: 60, slim: 184 }[size] - top * z),
    z,
  };
}

/**
 * The same notes at full size, as a narrow pane opens the board: the newest
 * note's column beside the tools.
 */
export function padOpenSeat(notes: readonly Note[]) {
  const top = topRow(notes);
  return {
    x: 84 - (notes.at(-1)?.x ?? COLUMNS[0]),
    y: TOP - top,
    z: 1,
  };
}
