/**
 * Passages between the rendered Document and the discussion anchors. Like the core,
 * matching ignores white space, so text copied across blocks or formatting still matches.
 */
import type { NewSelection } from "@/lib/api/discussions";

const CONTEXT = 40;

type Point = { node: Text; offset: number };

function textNodes(root: Node): Text[] {
  const walker = root.ownerDocument!.createTreeWalker(
    root,
    NodeFilter.SHOW_TEXT,
  );
  const nodes: Text[] = [];
  while (walker.nextNode()) nodes.push(walker.currentNode as Text);
  return nodes;
}

const compact = (text: string) => text.replace(/\s/g, "");

/** The person's selection inside `root`, or null when there is none there. */
export function readSelection(root: HTMLElement): NewSelection | null {
  const selection = root.ownerDocument.getSelection();
  if (!selection || selection.isCollapsed || selection.rangeCount === 0)
    return null;
  const range = selection.getRangeAt(0);
  if (
    !root.contains(range.startContainer) ||
    !root.contains(range.endContainer)
  )
    return null;
  const quote = range.toString().replace(/\s+/g, " ").trim();
  if (!quote) return null;
  const before = range.cloneRange();
  before.selectNodeContents(root);
  before.setEnd(range.startContainer, range.startOffset);
  const after = range.cloneRange();
  after.selectNodeContents(root);
  after.setStart(range.endContainer, range.endOffset);
  return {
    quote,
    prefix: before.toString().slice(-CONTEXT),
    suffix: after.toString().slice(0, CONTEXT),
  };
}

const commonSuffix = (a: string, b: string) => {
  let n = 0;
  while (n < a.length && n < b.length && a.at(-1 - n) === b.at(-1 - n)) n++;
  return n;
};
const commonPrefix = (a: string, b: string) => {
  let n = 0;
  while (n < a.length && n < b.length && a[n] === b[n]) n++;
  return n;
};

/**
 * Where an attached passage is on screen: the match whose surroundings agree best, and
 * the `occurrence` the core named when they do not tell them apart.
 */
export function findPassage(
  root: HTMLElement,
  passage: NewSelection & { occurrence: number },
): Range | null {
  const quote = compact(passage.quote);
  if (!quote) return null;
  let text = "";
  const points: Point[] = [];
  for (const node of textNodes(root)) {
    for (let offset = 0; offset < node.data.length; offset++) {
      if (/\s/.test(node.data[offset]!)) continue;
      text += node.data[offset];
      points.push({ node, offset });
    }
  }
  const prefix = compact(passage.prefix);
  const suffix = compact(passage.suffix);
  const matches: { start: number; score: number }[] = [];
  for (
    let start = text.indexOf(quote);
    start >= 0;
    start = text.indexOf(quote, start + 1)
  ) {
    matches.push({
      start,
      score:
        commonSuffix(text.slice(0, start), prefix) +
        commonPrefix(text.slice(start + quote.length), suffix),
    });
  }
  const best = Math.max(...matches.map((match) => match.score));
  const likely = matches.filter((match) => match.score === best);
  const found =
    likely.length === 1
      ? likely[0]
      : matches[Math.min(passage.occurrence, matches.length - 1)];
  if (!found) return null;
  const first = points[found.start]!;
  const last = points[found.start + quote.length - 1]!;
  const range = root.ownerDocument.createRange();
  range.setStart(first.node, first.offset);
  range.setEnd(last.node, last.offset + 1);
  return range;
}
