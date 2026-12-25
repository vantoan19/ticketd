/** The marks on commented passages, painted with the CSS Custom Highlight API. */
import { useEffect, useState } from "react";
import type { Discussion, NewSelection } from "@/lib/api/discussions";
import type { Surface } from "./surface";
import { findPassage } from "./passage";

const MARKS = "document-discussion";

/** Each open record's marks; they share one highlight, which every change repaints. */
const marked = new Map<HTMLElement, Range[]>();

function highlights(): HighlightRegistry | null {
  const css = (globalThis as { CSS?: { highlights?: HighlightRegistry } }).CSS;
  return css?.highlights && typeof Highlight === "function"
    ? css.highlights
    : null;
}

/** What it takes to mark a passage; one still being commented on has no discussion yet. */
export type Marked = Pick<
  Discussion,
  "id" | "source" | "anchor_state" | "resolved_at" | "entry_count"
> & { anchor: NewSelection | null };

function passageOf(body: HTMLElement, discussion: Marked) {
  const { anchor, anchor_state: state } = discussion;
  if (!anchor || state.state !== "attached") return null;
  return findPassage(body, {
    quote: anchor.quote,
    prefix: anchor.prefix,
    suffix: anchor.suffix,
    occurrence: state.occurrence,
  });
}

/** A commented passage's count, placed beside it. */
export type Chip = { id: string; count: number; top: number; left: number };

const BLOCKS = "p, li, h1, h2, h3, h4, h5, h6, blockquote, pre, td";
const CHIP_WIDTH = 37;
const CHIP_HEIGHT = 26;
const CHIP_GAP = 4;

/** The block a chip sits at the end of, unless the person is editing it. */
function blockOf(range: Range) {
  const node = range.startContainer.parentElement;
  return node?.closest("[contenteditable='true']")
    ? null
    : (node?.closest<HTMLElement>(BLOCKS) ?? null);
}

/** The heading a passage sits under, if it has one. */
export function headingOf(body: HTMLElement | null, discussion: Marked) {
  const range = body && passageOf(body, discussion);
  if (!body || !range) return null;
  const headings = Array.from(body.querySelectorAll("h1, h2, h3, h4, h5, h6"));
  const before = [...headings]
    .reverse()
    .find(
      (heading) =>
        heading.compareDocumentPosition(range.startContainer) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    );
  return before?.textContent?.trim() || null;
}

/**
 * Where each commented passage's count goes. The text keeps room for it, and the
 * positions are against `root`'s parent, which scrolls them with the text.
 */
export function useChips(
  root: HTMLElement | null,
  items: Marked[],
  elementOf: Surface["elementOf"],
  inline = false,
) {
  const [chips, setChips] = useState<Chip[]>([]);
  useEffect(() => {
    // Inline counts live in the column, so they move when the column does.
    const parent = inline ? root : root?.parentElement;
    if (!root || !parent) return;
    let blocks: HTMLElement[] = [];
    const clear = () => {
      for (const block of blocks) block.removeAttribute("data-discussed");
      blocks = [];
    };
    const place = () => {
      clear();
      const found = items
        .filter((item) => !item.resolved_at)
        .flatMap((item) => {
          const body = elementOf(item.source);
          const range = body && passageOf(body, item);
          const block = range && blockOf(range);
          if (!range || !block) return [];
          // Set before measuring: it decides how the text wraps.
          block.setAttribute("data-discussed", inline ? "inline" : "");
          blocks.push(block);
          return [{ item, range, block }];
        });
      const origin = parent.getBoundingClientRect();
      const next: Chip[] = [];
      for (const { item, range, block } of found) {
        const lines = range.getClientRects?.();
        const line = lines?.[inline ? lines.length - 1 : 0];
        if (!line) continue;
        const count = { id: item.id, count: item.entry_count };
        const box = block.getBoundingClientRect();
        // Centred on its line: the text's own box is shorter than the line's.
        let top =
          line.top +
          (line.height - CHIP_HEIGHT) / 2 -
          origin.top +
          parent.scrollTop;
        let left: number;
        if (inline) {
          // After the last word; on a line of its own when that one is full.
          const before = next.filter((chip) => chip.id !== item.id);
          let at = line.right + CHIP_GAP;
          let middle = line.top + line.height / 2;
          const below = at + CHIP_WIDTH > box.right;
          if (below) block.setAttribute("data-discussed", "below");
          if (below) {
            at = box.left + CHIP_GAP;
            middle = block.getBoundingClientRect().bottom - CHIP_HEIGHT / 2;
          }
          top = middle - CHIP_HEIGHT / 2 - origin.top + parent.scrollTop;
          left = at - origin.left;
          const shared = before.filter((chip) => Math.abs(chip.top - top) < 8);
          left += (CHIP_WIDTH + CHIP_GAP) * shared.length;
        } else {
          const shared = next.filter((chip) => Math.abs(chip.top - top) < 8);
          left = box.right - origin.left - CHIP_WIDTH * (shared.length + 1);
        }
        next.push({ ...count, top, left });
      }
      setChips((current) =>
        JSON.stringify(current) === JSON.stringify(next) ? current : next,
      );
    };
    place();
    const redraws = new MutationObserver(place);
    redraws.observe(root, {
      childList: true,
      characterData: true,
      subtree: true,
    });
    const resizes =
      typeof ResizeObserver === "function" ? new ResizeObserver(place) : null;
    resizes?.observe(root);
    return () => {
      redraws.disconnect();
      resizes?.disconnect();
      clear();
      setChips([]);
    };
  }, [root, items, elementOf, inline]);
  return chips;
}

/** Marks the passages of open discussions, again whenever the texts redraw. */
export function useMarks(
  root: HTMLElement | null,
  items: Marked[],
  elementOf: Surface["elementOf"],
) {
  useEffect(() => {
    const registry = highlights();
    if (!root || !registry) return;
    const paint = () => {
      const ranges = items
        .filter((item) => !item.resolved_at)
        .flatMap((item) => {
          const body = elementOf(item.source);
          return (body && passageOf(body, item)) ?? [];
        });
      marked.set(root, ranges);
      registry.set(MARKS, new Highlight(...[...marked.values()].flat()));
    };
    paint();
    const observer = new MutationObserver(paint);
    observer.observe(root, {
      childList: true,
      characterData: true,
      subtree: true,
    });
    return () => {
      observer.disconnect();
      marked.delete(root);
      registry.set(MARKS, new Highlight(...[...marked.values()].flat()));
    };
  }, [root, items, elementOf]);
}

export function showPassage(body: HTMLElement | null, discussion: Discussion) {
  if (!body) return;
  const range = passageOf(body, discussion);
  if (!range) return;
  range.startContainer.parentElement?.scrollIntoView?.({ block: "center" });
  const selection = body.ownerDocument.getSelection();
  selection?.removeAllRanges();
  selection?.addRange(range);
}
