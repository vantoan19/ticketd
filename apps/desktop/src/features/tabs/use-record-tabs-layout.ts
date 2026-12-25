import {
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type FocusEvent,
  type RefObject,
} from "react";
import type { OwnerTabs } from "./owner-tabs";
import { MIN_MAIN_WIDTH, remainingMainWidth } from "./tabs-storage";

const NOOP_SUBSCRIBE = () => () => {};
const EMPTY_COUNT = () => 0;
const TABS_TOGGLE = 'button[aria-label="Tabs"]';

/**
 * Tabs stays open from one main object to the next. Where only one pane fits,
 * an empty panel would hide the record, so it closes unless the person opened
 * it there. Pass `store: null` while the record is off screen.
 */
export function useCloseEmptyTabsInSinglePane({
  store,
  open,
  empty,
  singlePane,
  closePanel,
}: {
  store: OwnerTabs | null;
  open: boolean;
  empty: boolean;
  singlePane: boolean;
  closePanel: () => void;
}) {
  const previous = useRef<{
    store: OwnerTabs | null;
    open: boolean;
    singlePane: boolean;
  }>({ store: null, open: false, singlePane: false });
  useLayoutEffect(() => {
    const last = previous.current;
    previous.current = { store, open, singlePane };
    if (!store || !singlePane || !empty) return;
    const sameRecord = last.store === store;
    const openedHere = sameRecord && !last.open;
    if (openedHere || (sameRecord && last.singlePane)) return;
    closePanel();
  }, [store, open, empty, singlePane, closePanel]);
}

export function useRecordTabsLayout({
  store,
  open,
  canvasWidth,
  panelWidth,
  mainRef,
  closePanel,
  preserveOpenerOnReopen = false,
}: {
  store: OwnerTabs | null;
  open: boolean;
  canvasWidth: number;
  panelWidth: number;
  mainRef: RefObject<HTMLElement | null>;
  closePanel: () => void;
  preserveOpenerOnReopen?: boolean;
}) {
  const [manuallyExpanded, setManuallyExpanded] = useState(false);
  if (!open && manuallyExpanded) setManuallyExpanded(false);

  const singlePane =
    open &&
    remainingMainWidth(canvasWidth, true, panelWidth, 0) < MIN_MAIN_WIDTH;
  const expanded = open && (singlePane || manuallyExpanded);
  const count = useSyncExternalStore(
    store?.subscribe ?? NOOP_SUBSCRIBE,
    store ? () => store.snapshot().open.length : EMPTY_COUNT,
  );
  useCloseEmptyTabsInSinglePane({
    store,
    open,
    empty: count === 0,
    singlePane,
    closePanel,
  });
  const previous = useRef({ store, count });
  const origin = useRef<HTMLElement | null>(null);
  const returnFocus = useRef(false);

  function restore() {
    if (singlePane) {
      returnFocus.current = true;
      closePanel();
    } else {
      setManuallyExpanded(false);
    }
  }

  useLayoutEffect(() => {
    const last = previous.current;
    previous.current = { store, count };
    if (last.store === store && last.count > 0 && count === 0 && open) {
      returnFocus.current = true;
      closePanel();
    }
    if (open || !returnFocus.current) return;
    returnFocus.current = false;
    const main = mainRef.current;
    const target = origin.current;
    if (
      target &&
      main?.parentElement?.contains(target) &&
      !target.closest('[hidden], [inert], [aria-hidden="true"]')
    ) {
      target.focus({ preventScroll: true });
      if (document.activeElement === target) return;
    }
    main
      ?.querySelector<HTMLElement>(TABS_TOGGLE)
      ?.focus({ preventScroll: true });
  }, [store, count, open, mainRef, closePanel]);

  return {
    expanded,
    singlePane,
    restore,
    toggle: expanded ? restore : () => setManuallyExpanded(true),
    rememberFocus: (event: FocusEvent<HTMLElement>) => {
      if (
        event.target instanceof HTMLElement &&
        event.currentTarget.contains(event.target) &&
        !event.target.closest("[data-tabs-panel]") &&
        !(
          preserveOpenerOnReopen &&
          count > 0 &&
          event.target.matches(TABS_TOGGLE)
        )
      )
        origin.current = event.target;
    },
  };
}
