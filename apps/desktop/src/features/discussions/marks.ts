/** The marks on commented passages, painted with the CSS Custom Highlight API. */
import { useEffect } from "react";
import type { Discussion } from "@/lib/api/discussions";
import { findPassage } from "./passage";

const MARKS = "document-discussion";

/** Each open Document's marks; they share one highlight, which every change repaints. */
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

/** Marks the passages of open discussions, again whenever the body redraws. */
export function useMarks(body: HTMLElement | null, items: Discussion[]) {
  useEffect(() => {
    const registry = highlights();
    if (!body || !registry) return;
    const paint = () => {
      const ranges = items
        .filter((item) => !item.resolved_at)
        .flatMap((item) => passageOf(body, item) ?? []);
      marked.set(body, ranges);
      registry.set(MARKS, new Highlight(...[...marked.values()].flat()));
    };
    paint();
    const observer = new MutationObserver(paint);
    observer.observe(body, {
      childList: true,
      characterData: true,
      subtree: true,
    });
    return () => {
      observer.disconnect();
      marked.delete(body);
      registry.set(MARKS, new Highlight(...[...marked.values()].flat()));
    };
  }, [body, items]);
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
