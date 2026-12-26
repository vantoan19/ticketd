import type { BoardPreview } from "./api";
import { wells, wire } from "./arrange";

/** A note's Markdown as one line of plain text, as a small card shows it. */
export const plainText = (markdown: string) =>
  markdown
    .replace(/^#{1,3}\s+/gm, "")
    .replace(/^[-*]\s+/gm, "")
    .replace(/\*\*([^*]+)\*\*/g, "$1")
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
    .replace(/`([^`]+)`/g, "$1")
    .replace(/\s*\n+\s*/g, " · ")
    .trim();

const round = (value: number) => Math.round(value * 10) / 10;

/**
 * Where each note, group and connector sits on a board's card: the board's real
 * layout, scaled between 42% and 50% so its width fits.
 */
export function previewLayout(
  { notes, left, top, width }: BoardPreview,
  heights: ReadonlyMap<string, number>,
  cardWidth: number,
) {
  const boxes = notes.map((note) => ({
    id: note.id,
    group: note.group,
    box: {
      x: note.x,
      y: note.y,
      w: note.width,
      h: heights.get(note.id) ?? 0,
    },
  }));
  const groups = [...wells(boxes).values()];
  const x0 = Math.min(left, ...groups.map((box) => box.x));
  const right = Math.max(left + width, ...groups.map((box) => box.x + box.w));
  const scale = Math.min(
    0.5,
    Math.max(0.42, (cardWidth - 32) / (right - x0 || 1)),
  );
  const y0 = Math.min(top, ...groups.map((box) => box.y));
  const put = (box: { x: number; y: number; w: number; h: number }) => ({
    x: round(box.x * scale + 16 - x0 * scale),
    y: round(box.y * scale + 16 - y0 * scale),
    w: round(box.w * scale),
    h: round(box.h * scale),
  });
  const drawn = new Map(boxes.map(({ id, box }) => [id, put(box)]));
  return {
    notes: notes.map((note) => {
      const box = drawn.get(note.id)!;
      return {
        note,
        ...box,
        lines: Math.max(1, Math.floor((box.h - 10) / 13)),
      };
    }),
    groups: groups.map(put),
    // Too small for arrowheads.
    d: notes
      .flatMap((note) =>
        (note.connects ?? []).map((to) => {
          const a = drawn.get(note.id);
          const z = drawn.get(to);
          return a && z ? wire(a, z).d : "";
        }),
      )
      .join(""),
  };
}
