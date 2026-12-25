import { createContext, useContext, useEffect, useEffectEvent } from "react";

export type PageLeaveSubscribe = (listener: () => void) => () => void;

/**
 * Reference-stable subscription channel for page departures and kept-page hides.
 * Closed menus never subscribe and never re-render on page switches; only an
 * open menu subscribes while open so it closes before the next page paints.
 */
export const PageLeaveContext = createContext<PageLeaveSubscribe | null>(null);

/** Runs `onHide` when the enclosing kept page hides or the enclosing view switches pages. */
export function useOnPageHide(active: boolean, onHide: () => void) {
  const subscribe = useContext(PageLeaveContext);
  const handleHide = useEffectEvent(onHide);
  useEffect(() => {
    if (!active || !subscribe) return;
    return subscribe(() => handleHide());
  }, [active, subscribe]);
}

/**
 * Increments when an enclosing `Kept` page wakes back up after being hidden.
 * Presence uses this to settle removals that happened while hidden without
 * playing an exit motion on return.
 */
export const KeptVisitContext = createContext(0);

export function useKeptVisit(): number {
  return useContext(KeptVisitContext);
}

/** Variant key used by `departure`, `Appear` and `Space` so `Presence` can
 *  skip exit motion for items that left while a kept page was hidden. */
export const EXIT_VARIANT = "__ticketd_exit__";

/** Sentinel passed as `AnimatePresence`'s `custom` on the return render of a kept page. */
export const INSTANT_EXIT = Symbol("instant-exit");
