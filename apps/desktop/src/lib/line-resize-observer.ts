import { flushSync } from "react-dom";

type RefitEntry =
  | { readonly twoPhase: false; readonly run: () => void }
  | { readonly twoPhase: true; readonly run: () => (() => void) | void };

// A single observer serves the measured lines of a list or board.
let lines: ResizeObserver | null = null;
const refits = new Map<Element, RefitEntry>();

function ensureObserver() {
  lines ??= new ResizeObserver((entries) => {
    const twoPhaseDue = new Set<() => (() => void) | void>();
    const syncDue = new Set<() => void>();
    // A line hidden with its page keeps its fit for the next visit.
    for (const { target } of entries) {
      if (isContentVisibilityHidden(target)) continue;
      const entry = refits.get(target);
      if (!entry) continue;
      if (entry.twoPhase) twoPhaseDue.add(entry.run);
      else syncDue.add(entry.run);
    }
    if (twoPhaseDue.size === 0 && syncDue.size === 0) return;

    // Phase 1: measure all two-phase lines while the DOM is untouched.
    const commits: Array<() => void> = [];
    for (const measure of twoPhaseDue) {
      const commit = measure();
      if (commit) commits.push(commit);
    }

    if (commits.length === 0 && syncDue.size === 0) return;
    // Phase 2: commit all changed fits before paint in one synchronous flush.
    flushSync(() => {
      for (const commit of commits) commit();
      for (const run of syncDue) run();
    });
  });
  return lines;
}

export function observeMeasuredLine(line: Element, fit: () => void) {
  const observer = ensureObserver();
  refits.set(line, { twoPhase: false, run: fit });
  observer.observe(line);
  return () => {
    refits.delete(line);
    lines?.unobserve(line);
  };
}

/**
 * Two-phase variant: `measure` reads layout geometry and returns a commit
 * callback only when React state must change, avoiding interleaved read/write
 * layout thrashing and redundant `flushSync` passes when fits are unchanged.
 */
export function observeMeasuredLineTwoPhase(
  line: Element,
  measure: () => (() => void) | void,
) {
  const observer = ensureObserver();
  refits.set(line, { twoPhase: true, run: measure });
  observer.observe(line);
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
