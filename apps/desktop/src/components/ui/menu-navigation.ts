import * as React from "react";

/**
 * Below this window width a submenu opens in place of its menu, under a back
 * row, so nothing overlaps or leaves the window (drawn on the narrow boards).
 */
const NARROW_MENU_WIDTH = 560;
function subscribeResize(notify: () => void) {
  window.addEventListener("resize", notify);
  return () => window.removeEventListener("resize", notify);
}
export function useNarrowWindow() {
  return React.useSyncExternalStore(
    subscribeResize,
    () => window.innerWidth < NARROW_MENU_WIDTH,
    () => false,
  );
}

/**
 * On open in narrow mode, focus the current choice (a checked radio or
 * checkbox), else the back row. Radix's own open focus (it moves focus to the
 * content, whose roving focus group hands it to the first row, the back row)
 * runs in a parent effect after this component's, and Radix places its
 * `onOpenAutoFocus` after any prop, so it cannot be replaced: this waits a
 * microtask, until every mount effect has run, then takes focus. Focusing a
 * row marks it `data-highlighted`, which RowHighlight fills.
 */
export function useMenuOpenFocus(enabled: boolean) {
  const [probe, setProbe] = React.useState<HTMLSpanElement | null>(null);
  React.useEffect(() => {
    if (!enabled) return;
    const menu = probe?.closest<HTMLElement>('[role="menu"]');
    let live = true;
    queueMicrotask(() => {
      if (!live || !menu?.isConnected) return;
      const current = menu.querySelector<HTMLElement>(
        '[role="menuitemradio"][aria-checked="true"], [role="menuitemcheckbox"][aria-checked="true"]',
      );
      (current ?? menu.querySelector<HTMLElement>("[data-back]"))?.focus({
        preventScroll: true,
      });
      current?.scrollIntoView?.({ block: "nearest" });
    });
    return () => {
      live = false;
    };
  }, [enabled, probe]);
  return setProbe;
}
