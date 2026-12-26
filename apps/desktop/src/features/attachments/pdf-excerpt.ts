/** The words kept with a pinned PDF region, so the place reads without the page. */

/** One run of text, its top and bottom in parts of 10,000 of the page's height. */
export type PdfText = { text: string; top: number; bottom: number };

/** A region usually sits a little off the line it is about. */
const MARGIN = 100;
const LIMIT = 600;

export function excerptAt(
  runs: readonly PdfText[],
  { y, height }: { y: number; height: number },
) {
  const text = runs
    .filter((run) => run.bottom >= y - MARGIN && run.top <= y + height + MARGIN)
    .map((run) => run.text)
    .join(" ")
    .replace(/\s+/g, " ")
    .trim();
  return Array.from(text).slice(0, LIMIT).join("");
}
