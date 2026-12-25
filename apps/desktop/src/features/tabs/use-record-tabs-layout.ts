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
const NO_SNAPSHOT = () => null;
const TABS_TOGGLE = 'button[aria-label="Tabs"]';

/** The tab selection each record had when it was last on screen. */
const seenSelection = new WeakMap<OwnerTabs, number>();

/**
 * Whether the Tabs panel shows, and whether it fills the only pane. The panel
 * stays open from one main object to the next, but where only one pane fits it
 * would hide the record just opened. There the record comes first, unless the
 * person opened Tabs on it, or opened a tab for it on the way (a page moved from
 * another window). Narrowing the window keeps a tab in view, never an empty panel.
 *
 * This is decided while rendering, so a panel that won't show never takes focus.
 * Pass `store: null` while the record is off screen.
 */
export function useTabsPanelShown({
  store,
  open,
  canvasWidth,
  panelWidth,
  arriveOnTabs = false,
  closePanel,
}: {
  store: OwnerTabs | null;
  open: boolean;
  canvasWidth: number;
  panelWidth: number;
  /** Opens a record on its tabs, if it has any, instead of on the record. */
  arriveOnTabs?: boolean;
  closePanel: () => void;
}) {
  const snapshot = useSyncExternalStore(
    store?.subscribe ?? NOOP_SUBSCRIBE,
    store?.snapshot ?? NO_SNAPSHOT,
  );
  const selection = snapshot?.selectionVersion ?? 0;
  const hasTabs = (snapshot?.open.length ?? 0) > 0;
  const onePane =
    remainingMainWidth(canvasWidth, true, panelWidth, 0) < MIN_MAIN_WIDTH;

  const [last, setLast] = useState<{
    store: OwnerTabs | null;
    open: boolean;
    mayFill: boolean;
  }>({ store: null, open: false, mayFill: false });
  let mayFill = last.mayFill;
  if (last.store !== store) {
    mayFill =
      store !== null &&
      ((arriveOnTabs && hasTabs) ||
        selection !== (seenSelection.get(store) ?? 0));
  } else if (open && !last.open) {
    mayFill = true;
  } else if (open && canvasWidth > 0 && !onePane) {
    mayFill = hasTabs;
  }
  if (last.store !== store || last.open !== open || last.mayFill !== mayFill) {
    setLast({ store, open, mayFill });
  }
  const shown = open && (!onePane || mayFill);

  useLayoutEffect(() => {
    if (store) seenSelection.set(store, selection);
  }, [store, selection]);
  useLayoutEffect(() => {
    if (store && open && !shown) closePanel();
  }, [store, open, shown, closePanel]);

  return { shown, singlePane: shown && onePane };
}

export function useRecordTabsLayout({
  store,
  open: requested,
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
  const count = useSyncExternalStore(
    store?.subscribe ?? NOOP_SUBSCRIBE,
    store ? () => store.snapshot().open.length : () => 0,
  );
  const previous = useRef({ store, count });
  const origin = useRef<HTMLElement | null>(null);
  const returnFocus = useRef(false);
  const focusInTabs = useRef(false);
  const { shown: open, singlePane } = useTabsPanelShown({
    store,
    open: requested,
    canvasWidth,
    panelWidth,
    closePanel: () => {
      returnFocus.current =
        previous.current.store === store &&
        focusInTabs.current &&
        document.activeElement === document.body;
      closePanel();
    },
  });
  const [manuallyExpanded, setManuallyExpanded] = useState(false);
  if (!open && manuallyExpanded) setManuallyExpanded(false);
  const expanded = open && (singlePane || manuallyExpanded);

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
    open,
    expanded,
    singlePane,
    restore,
    toggle: expanded ? restore : () => setManuallyExpanded(true),
    rememberFocus: (event: FocusEvent<HTMLElement>) => {
      if (
        !(event.target instanceof HTMLElement) ||
        !event.currentTarget.contains(event.target)
      )
        return;
      focusInTabs.current = Boolean(event.target.closest("[data-tabs-panel]"));
      if (
        !focusInTabs.current &&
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
