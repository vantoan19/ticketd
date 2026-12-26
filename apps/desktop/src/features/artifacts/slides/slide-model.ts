import type { Deck, DeckSlide } from "@/lib/api/artifact-viewers";
import type { ViewerPlace } from "../viewer-place";

/**
 * Where an entry opens: the slide with the deck's own ID, or the first slide
 * with why not. A slide that now stands at the same number is not the same one.
 */
export function enter(
  deck: Deck,
  entry: ViewerPlace | undefined,
): { index: number; notice: string | null } {
  if (entry?.kind !== "slide") return { index: 0, notice: null };
  const index = deck.slides.findIndex((slide) => slide.id === entry.id);
  return index < 0
    ? {
        index: 0,
        notice: `Slide ${entry.number} is not in this version. Showing the start.`,
      }
    : { index, notice: null };
}

/** The words in the largest type on a slide, which name it in the slide list. */
export function slideTitle(slide: DeckSlide) {
  let title = "";
  let size = 0;
  for (const shape of slide.shapes)
    for (const paragraph of shape.text?.paragraphs ?? []) {
      const text = paragraph.runs
        .map((run) => run.text)
        .join("")
        .trim();
      const largest = Math.max(0, ...paragraph.runs.map((run) => run.size));
      if (text && largest > size) [title, size] = [text, largest];
    }
  return title;
}

/** One sentence for what a slide holds and is not drawn. */
export function missingSentence(missing: readonly string[]) {
  if (!missing.length) return null;
  const last = missing.at(-1)!;
  const list =
    missing.length === 1
      ? last
      : `${missing.slice(0, -1).join(", ")} and ${last}`;
  return `This slide isn’t complete here. Not shown: ${list}.`;
}
