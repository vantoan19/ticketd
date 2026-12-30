// A label must not open, or outlive the moment, a menu, select or dialog is
// layered over its trigger. A tooltip inside that overlay is unaffected, and a
// list always shown in a dialog or pane (a picker) is not an overlay.
const OVERLAY =
  '[role="dialog"], [role="alertdialog"], [role="menu"], [data-radix-popper-content-wrapper] [role="listbox"]';

// Shared DOM mutation tracker so 120Hz tooltip pointermove checks are O(1)
// when no DOM mutations occurred, instead of running querySelectorAll(OVERLAY)
// on every mouse movement.
let overlayObserver: MutationObserver | null = null;
let observedBody: HTMLElement | null = null;
let observerCtor: typeof MutationObserver | null = null;
let overlayCacheValid = false;
let cachedOverlays: Element[] = [];
let mountedTooltips = 0;
const openTooltipListeners = new Set<() => void>();

function disconnectOverlayObserver() {
  overlayObserver?.disconnect();
  overlayObserver = null;
  observedBody = null;
  observerCtor = null;
  overlayCacheValid = false;
  cachedOverlays = [];
}

export function resetOverlayObserverForTests() {
  disconnectOverlayObserver();
  openTooltipListeners.clear();
  mountedTooltips = 0;
}

function ensureOverlayObserver(): MutationObserver | null {
  if (
    typeof document === "undefined" ||
    typeof MutationObserver === "undefined" ||
    !document.body
  ) {
    return null;
  }
  if (mountedTooltips === 0 && openTooltipListeners.size === 0) {
    return null;
  }
  if (
    overlayObserver &&
    observedBody === document.body &&
    observerCtor === globalThis.MutationObserver
  ) {
    return overlayObserver;
  }
  disconnectOverlayObserver();
  observedBody = document.body;
  observerCtor = globalThis.MutationObserver;
  overlayObserver = new MutationObserver(() => {
    overlayCacheValid = false;
    if (openTooltipListeners.size > 0) {
      for (const listener of openTooltipListeners) listener();
    }
  });
  overlayObserver.observe(document.body, {
    childList: true,
    subtree: true,
    attributes: true,
    attributeFilter: ["role", "data-radix-popper-content-wrapper"],
  });
  return overlayObserver;
}

function currentOverlays(): readonly Element[] {
  if (typeof document === "undefined") return [];
  const observer = ensureOverlayObserver();
  if (!observer) {
    return Array.from(document.querySelectorAll(OVERLAY));
  }
  // Catch synchronous DOM mutations in the same tick before microtasks flush.
  if (overlayCacheValid && observer.takeRecords().length > 0) {
    overlayCacheValid = false;
    if (openTooltipListeners.size > 0) {
      queueMicrotask(() => {
        for (const listener of openTooltipListeners) listener();
      });
    }
  }
  if (!overlayCacheValid) {
    cachedOverlays = Array.from(document.querySelectorAll(OVERLAY));
    overlayCacheValid = true;
  }
  return cachedOverlays;
}

export function registerTooltipMount(): () => void {
  mountedTooltips += 1;
  return () => {
    mountedTooltips = Math.max(0, mountedTooltips - 1);
    if (mountedTooltips === 0 && openTooltipListeners.size === 0) {
      disconnectOverlayObserver();
    }
  };
}

export function subscribeOverlayChanges(listener: () => void): () => void {
  openTooltipListeners.add(listener);
  ensureOverlayObserver();
  return () => {
    openTooltipListeners.delete(listener);
    if (mountedTooltips === 0 && openTooltipListeners.size === 0) {
      disconnectOverlayObserver();
    }
  };
}

export function coveredByOverlay(trigger: Element | null): boolean {
  const overlays = currentOverlays();
  if (overlays.length === 0) return false;
  for (const overlay of overlays) {
    if (!trigger || !overlay.contains(trigger)) return true;
  }
  return false;
}
