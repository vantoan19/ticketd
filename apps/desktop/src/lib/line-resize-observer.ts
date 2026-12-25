import { flushSync } from "react-dom";

// A single observer serves the measured lines of a list or board.
let lines: ResizeObserver | null = null;
const refits = new Map<Element, () => void>();
export function observeMeasuredLine(line: Element, fit: () => void) {
  lines ??= new ResizeObserver((entries) => {
    // A line hidden with its page keeps its fit for the next visit.
    const shown = entries.filter(
      ({ target }) => !isContentVisibilityHidden(target),
    );
    if (shown.length === 0) return;
    // Before the paint, so a row that comes into view already has its fit.
    flushSync(() => {
      for (const { target } of shown) refits.get(target)?.();
    });
  });
  refits.set(line, fit);
  lines.observe(line);
  return () => {
    refits.delete(line);
    lines?.unobserve(line);
  };
}

/** Whether the browser skips this row (`content-visibility: auto`). Measuring one lays it
    out alone, row after row; the observer reports it when it comes near the view. */
export function isContentVisibilityHidden(line: Element) {
  return !(line.checkVisibility?.({ contentVisibilityAuto: true }) ?? true);
}
