/** The marks on commented passages, painted with the CSS Custom Highlight API. */
import { useEffect } from "react";
import type { Discussion } from "@/lib/api/discussions";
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

function passageOf(body: HTMLElement, discussion: Discussion) {
  const { anchor, anchor_state: state } = discussion;
  if (!anchor || state.state !== "attached") return null;
  return findPassage(body, {
    quote: anchor.quote,
    prefix: anchor.prefix,
    suffix: anchor.suffix,
    occurrence: state.occurrence,
  });
}

/** Marks the passages of open discussions, again whenever the texts redraw. */
export function useMarks(
  root: HTMLElement | null,
  items: Discussion[],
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
