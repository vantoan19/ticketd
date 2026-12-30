import { flushSync } from "react-dom";

type RefitEntry =
  | { readonly twoPhase: false; readonly run: () => void }
  | { readonly twoPhase: true; readonly run: () => (() => void) | void };

// A single observer serves the measured lines of a list or board.
let lines: ResizeObserver | null = null;
let observerCtor: typeof ResizeObserver | null = null;
const refits = new Map<Element, Set<RefitEntry>>();

function disconnectObserver() {
  if (typeof lines?.disconnect === "function") {
    lines.disconnect();
  }
  lines = null;
  observerCtor = null;
}

function ensureObserver() {
  if (lines && observerCtor === globalThis.ResizeObserver) {
    return lines;
  }
  disconnectObserver();
  observerCtor = globalThis.ResizeObserver;
  lines = new ResizeObserver((entries) => {
    const twoPhaseDue = new Set<() => (() => void) | void>();
    const syncDue = new Set<() => void>();
    // A line hidden with its page keeps its fit for the next visit.
    for (const { target } of entries) {
      if (isContentVisibilityHidden(target)) continue;
      const set = refits.get(target);
      if (!set) continue;
      for (const entry of set) {
        if (entry.twoPhase) twoPhaseDue.add(entry.run);
        else syncDue.add(entry.run);
      }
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
  for (const element of refits.keys()) {
    lines.observe(element);
  }
  return lines;
}

function subscribeLine(line: Element, entry: RefitEntry) {
  const observer = ensureObserver();
  let set = refits.get(line);
  if (!set) {
    set = new Set();
    refits.set(line, set);
    observer.observe(line);
  }
  set.add(entry);
  return () => {
    const current = refits.get(line);
    if (!current) return;
    current.delete(entry);
    if (current.size === 0) {
      refits.delete(line);
      lines?.unobserve(line);
      if (refits.size === 0) {
        disconnectObserver();
      }
    }
  };
}

export function observeMeasuredLine(line: Element, fit: () => void) {
  return subscribeLine(line, { twoPhase: false, run: fit });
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
  return subscribeLine(line, { twoPhase: true, run: measure });
}

/** Whether the browser skips this row (`content-visibility: auto`). Measuring one lays it
    out alone, row after row; the observer reports it when it comes near the view. */
export function isContentVisibilityHidden(line: Element) {
  return !(line.checkVisibility?.({ contentVisibilityAuto: true }) ?? true);
}
