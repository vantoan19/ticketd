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
 * person opens Tabs on it, or opened a tab for it on the way (a page moved from
 * another window). Narrowing the window keeps a tab in view, never an empty panel.
 *
 * Hiding is local to the record: `open`, which every main object shares, stays as
 * the person left it, so Tabs is back wherever both panes fit. Call `showHere` with
 * every control that opens the panel, since `open` may already be true.
 *
 * Pass `store: null` while the record is off screen.
 */
export function useTabsPanelShown({
  store,
  open,
  canvasWidth,
  panelWidth,
  minMainWidth = MIN_MAIN_WIDTH,
  arriveOnTabs = false,
  onHide,
}: {
  store: OwnerTabs | null;
  open: boolean;
  canvasWidth: number;
  panelWidth: number;
  minMainWidth?: number | undefined;
  /** Opens a record on its tabs, if it has any, instead of on the record. */
  arriveOnTabs?: boolean;
  /** The panel left the record on screen because the window became too narrow. */
  onHide: () => void;
}) {
  const snapshot = useSyncExternalStore(
    store?.subscribe ?? NOOP_SUBSCRIBE,
    store?.snapshot ?? NO_SNAPSHOT,
  );
  const selection = snapshot?.selectionVersion ?? 0;
  const hasTabs = (snapshot?.open.length ?? 0) > 0;

  const [last, setLast] = useState<{
    store: OwnerTabs | null;
    open: boolean;
    selection: number;
    width: number;
    mayFill: boolean;
  }>({ store: null, open: false, selection: 0, width: 0, mayFill: false });
  // A page measures 0 while it is hidden. Its last width still decides best.
  const width = canvasWidth > 0 ? canvasWidth : last.width;
  const onePane =
    remainingMainWidth(width, true, panelWidth, 0, minMainWidth) < minMainWidth;
  let mayFill = last.mayFill;
  if (last.store !== store) {
    mayFill =
      store !== null &&
      ((arriveOnTabs && hasTabs) ||
        selection !== (seenSelection.get(store) ?? 0));
  } else if (
    (open && !last.open) ||
    (selection !== last.selection && snapshot?.active)
  ) {
    mayFill = true;
  } else if (open && width > 0 && !onePane) {
    mayFill = hasTabs;
  }
  if (
    last.store !== store ||
    last.open !== open ||
    last.selection !== selection ||
    last.width !== width ||
    last.mayFill !== mayFill
  ) {
    setLast({ store, open, selection, width, mayFill });
  }
  const shown = open && (!onePane || mayFill);

  useLayoutEffect(() => {
    if (store) seenSelection.set(store, selection);
  }, [store, selection]);
  const shownFor = useRef<OwnerTabs | null>(null);
  useLayoutEffect(() => {
    const before = shownFor.current;
    shownFor.current = shown ? store : null;
    if (before && before === store && open && !shown) onHide();
  }, [store, open, shown, onHide]);

  return {
    shown,
    singlePane: shown && onePane,
    showHere: () => setLast((current) => ({ ...current, mayFill: true })),
  };
}

export function useRecordTabsLayout({
  store,
  open: requested,
  canvasWidth,
  panelWidth,
  mainRef,
  setPanelOpen,
  preserveOpenerOnReopen = false,
}: {
  store: OwnerTabs | null;
  open: boolean;
  canvasWidth: number;
  panelWidth: number;
  mainRef: RefObject<HTMLElement | null>;
  setPanelOpen: (open: boolean) => void;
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
  const {
    shown: open,
    singlePane,
    showHere,
  } = useTabsPanelShown({
    store,
    open: requested,
    canvasWidth,
    panelWidth,
    onHide: () => {
      returnFocus.current =
        focusInTabs.current && document.activeElement === document.body;
    },
  });
  const [manuallyExpanded, setManuallyExpanded] = useState(false);
  if (!open && manuallyExpanded) setManuallyExpanded(false);
  const expanded = open && (singlePane || manuallyExpanded);

  function openPanel() {
    showHere();
    setPanelOpen(true);
  }

  function restore() {
    if (singlePane) {
      returnFocus.current = true;
      setPanelOpen(false);
    } else {
      setManuallyExpanded(false);
    }
  }

  useLayoutEffect(() => {
    const last = previous.current;
    previous.current = { store, count };
    if (last.store === store && last.count > 0 && count === 0 && open) {
      returnFocus.current = true;
      setPanelOpen(false);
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
  }, [store, count, open, mainRef, setPanelOpen]);

  return {
    open,
    expanded,
    singlePane,
    openPanel,
    togglePanel: () => (open ? setPanelOpen(false) : openPanel()),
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
