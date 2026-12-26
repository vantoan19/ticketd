import type { BoardPreview } from "./api";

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
 * Where each note sits on a board's card: the board's real layout, scaled
 * between 42% and 50% so its width fits.
 */
export function previewLayout(
  { notes, left, top, width }: BoardPreview,
  heights: ReadonlyMap<string, number>,
  cardWidth: number,
) {
  const scale = Math.min(0.5, Math.max(0.42, (cardWidth - 32) / (width || 1)));
  return notes.map((note) => {
    const h = round((heights.get(note.id) ?? 0) * scale);
    return {
      note,
      x: round(note.x * scale + 16 - left * scale),
      y: round(note.y * scale + 16 - top * scale),
      w: round(note.width * scale),
      h,
      lines: Math.max(1, Math.floor((h - 10) / 13)),
    };
  });
}
