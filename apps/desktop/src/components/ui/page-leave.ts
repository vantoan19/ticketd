import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useEffectEvent,
  useRef,
  useState,
} from "react";
import { preserveNewerFocus } from "./use-focus-return";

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

/** Consumes the flag set when an overlay closes because its enclosing page hid. */
export const PageHideCloseContext = createContext<(() => boolean) | null>(null);

/**
 * Manages an overlay's open state so it closes immediately when its enclosing
 * kept page hides or switches away, and suppresses Radix's focus restoration
 * onto the now-hidden page.
 */
export function useCloseOnPageHide({
  open: controlled,
  defaultOpen = false,
  onOpenChange,
}: {
  open?: boolean | undefined;
  defaultOpen?: boolean | undefined;
  onOpenChange?: ((open: boolean) => void) | undefined;
}) {
  const [own, setOwn] = useState(defaultOpen);
  const open = controlled ?? own;
  const closedByPageHideRef = useRef(false);
  const consumePageHideClose = useCallback(() => {
    if (!closedByPageHideRef.current) return false;
    closedByPageHideRef.current = false;
    return true;
  }, []);
  const handleOpenChange = (next: boolean) => {
    if (next) closedByPageHideRef.current = false;
    if (controlled === undefined) setOwn(next);
    onOpenChange?.(next);
  };
  useOnPageHide(open, () => {
    closedByPageHideRef.current = true;
    handleOpenChange(false);
  });
  return { open, onOpenChange: handleOpenChange, consumePageHideClose };
}

/**
 * Wraps an overlay's `onCloseAutoFocus` so a close triggered by page-hide never
 * restores focus onto the hidden page, and otherwise preserves newer focus.
 */
export function usePageHideCloseAutoFocus(
  onCloseAutoFocus?: (event: Event) => void,
) {
  const consumePageHideClose = useContext(PageHideCloseContext);
  return (event: Event) => {
    if (consumePageHideClose?.()) {
      event.preventDefault();
      return;
    }
    onCloseAutoFocus?.(event);
    if (!event.defaultPrevented) preserveNewerFocus(event);
  };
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

/** True while a kept page that just became visible still has return reads settling. */
export const KeptSettlingContext = createContext(false);

export function useKeptSettling(): boolean {
  return useContext(KeptSettlingContext);
}

/** Variant key used by `departure`, `Appear` and `Space` so `Presence` can
 *  skip exit motion for items that left while a kept page was hidden. */
export const EXIT_VARIANT = "__ui_instant_exit__";

/** Sentinel passed as `AnimatePresence`'s `custom` on the return render of a kept page. */
export const INSTANT_EXIT = Symbol("instant-exit");
