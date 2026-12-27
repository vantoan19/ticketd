import type { BrowserScreenshotResult } from "@/lib/api/browser";

export interface OverlapRect {
  left: number;
  top: number;
  right: number;
  bottom: number;
  width?: number;
  height?: number;
}

export interface BrowserOverlayPlaceholder {
  /** Base64 PNG data URL when native region capture succeeded; `null` for calm fallback surface. */
  dataUrl: string | null;
  width: number;
  height: number;
}

export interface BrowserOverlayCoordinatorOptions {
  /** Returns the current viewport rectangle of the live native Browser view, or `null` when hidden/unmounted. */
  getTargetRect: () => OverlapRect | null;
  /** Captures a still frame of the live native Browser view before hiding it. */
  captureScreenshot: () => Promise<BrowserScreenshotResult>;
  /** Shows or hides the live native Browser view. */
  setVisible: (visible: boolean) => Promise<void> | void;
  /** Updates the rendered screenshot placeholder (`null` restores live view). */
  onPlaceholderChange: (placeholder: BrowserOverlayPlaceholder | null) => void;
  /** Optional notification when overlapped state flips between `false` and `true`. */
  onOverlapChange?: (overlapping: boolean) => void;
  /** Root node to observe for overlays. Defaults to `document.body`. */
  root?: HTMLElement | Document;
  /** Optional container whose descendants are ignored (e.g. the Browser tab's own host). */
  ignoreContainer?: () => HTMLElement | null;
  /** Injectable animation-frame scheduler for deterministic tests. */
  scheduleFrame?: (callback: () => void) => number;
  /** Injectable animation-frame canceller for deterministic tests. */
  cancelFrame?: (handle: number) => void;
}

export interface BrowserOverlayCoordinator {
  /** Re-evaluates overlapping ticketd overlays immediately. */
  checkNow: () => void;
  /** Whether at least one visible ticketd overlay currently intersects the target rect. */
  isOverlapped: () => boolean;
  /** Number of distinct visible overlays currently overlapping the target rect. */
  getOverlapCount: () => number;
  /** Disconnects all DOM/window observers and cancels pending transitions. */
  dispose: () => void;
}

/**
 * Selector covering ticketd overlay surfaces that must paint above a native child
 * Browser webview: dialogs, alertdialogs, menus, listboxes, tooltips, Radix poppers,
 * slot overlays, popovers, command palette, floating prompt cards, status-line toasts,
 * and any custom element annotated with `data-paints-over-native-views`.
 */
export const OVERLAY_SELECTOR = [
  '[role="dialog"]',
  '[role="alertdialog"]',
  '[role="menu"]',
  '[role="listbox"]',
  '[role="tooltip"]',
  "[data-radix-popper-content-wrapper]",
  '[data-slot$="-overlay"]',
  '[data-slot="popover-content"]',
  '[data-slot="tooltip-content"]',
  '[data-slot="command"]',
  '[data-slot="floating-prompt-card"]',
  '[data-slot="status-line"]',
  "[data-paints-over-native-views]",
].join(", ");

const OBSERVED_ATTRIBUTES = [
  "style",
  "class",
  "hidden",
  "inert",
  "aria-hidden",
  "data-state",
  "role",
  "data-slot",
  "data-paints-over-native-views",
];

function rectDimensions(rect: OverlapRect): { width: number; height: number } {
  const width = rect.width ?? rect.right - rect.left;
  const height = rect.height ?? rect.bottom - rect.top;
  return { width, height };
}

/**
 * Returns `true` when two axis-aligned rectangles have positive area and a
 * non-empty intersection (shared edges alone do not overlap).
 */
export function rectsOverlap(a: OverlapRect, b: OverlapRect): boolean {
  const aDim = rectDimensions(a);
  const bDim = rectDimensions(b);
  if (
    aDim.width <= 0 ||
    aDim.height <= 0 ||
    bDim.width <= 0 ||
    bDim.height <= 0
  ) {
    return false;
  }
  return (
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
  );
}

function isElementVisible(element: HTMLElement): boolean {
  if (!element.isConnected) return false;
  if (element.hasAttribute("hidden")) return false;
  if (element.getAttribute("aria-hidden") === "true") return false;
  if (element.hasAttribute("inert")) return false;

  const view = element.ownerDocument.defaultView;
  if (view && typeof view.getComputedStyle === "function") {
    const style = view.getComputedStyle(element);
    if (
      style.display === "none" ||
      style.visibility === "hidden" ||
      style.visibility === "collapse" ||
      style.opacity === "0"
    ) {
      return false;
    }
  } else {
    if (
      element.style.display === "none" ||
      element.style.visibility === "hidden" ||
      element.style.opacity === "0"
    ) {
      return false;
    }
  }

  return true;
}

/**
 * Collects distinct visible ticketd overlay elements intersecting `targetRect`.
 * A Radix popper wrapper that merely wraps another matched overlay child is
 * collapsed so a single popover/menu counts once.
 */
export function findOverlappingOverlays(
  root: HTMLElement | Document,
  targetRect: OverlapRect,
  ignoreContainer?: HTMLElement | null,
): HTMLElement[] {
  const targetDim = rectDimensions(targetRect);
  if (targetDim.width <= 0 || targetDim.height <= 0) {
    return [];
  }

  const candidates = Array.from(
    root.querySelectorAll<HTMLElement>(OVERLAY_SELECTOR),
  );
  const matched: HTMLElement[] = [];

  for (const element of candidates) {
    if (ignoreContainer?.contains(element)) continue;
    if (!isElementVisible(element)) continue;
    const rect = element.getBoundingClientRect();
    if (rectsOverlap(rect, targetRect)) {
      matched.push(element);
    }
  }

  if (matched.length <= 1) return matched;

  // Collapse a Radix popper wrapper when one of its descendants already matched
  // so a single popover/menu/tooltip does not inflate the overlap count.
  return matched.filter((element) => {
    if (!element.hasAttribute("data-radix-popper-content-wrapper")) return true;
    return !matched.some(
      (other) => other !== element && element.contains(other),
    );
  });
}

function defaultScheduleFrame(callback: () => void): number {
  if (typeof requestAnimationFrame === "function") {
    return requestAnimationFrame(() => callback());
  }
  return window.setTimeout(callback, 0);
}

function defaultCancelFrame(handle: number): void {
  if (typeof cancelAnimationFrame === "function") {
    cancelAnimationFrame(handle);
    return;
  }
  window.clearTimeout(handle);
}

/**
 * Coordinates swapping a live native Browser child webview with a still
 * screenshot whenever any ticketd overlay (dialog, menu, popover, tooltip,
 * command palette, notification, narrow Details popover) intersects its
 * viewport, and restoring the live view only after the final overlap closes.
 */
export function createBrowserOverlayCoordinator(
  options: BrowserOverlayCoordinatorOptions,
): BrowserOverlayCoordinator {
  const {
    getTargetRect,
    captureScreenshot,
    setVisible,
    onPlaceholderChange,
    onOverlapChange,
    ignoreContainer,
    scheduleFrame = defaultScheduleFrame,
    cancelFrame = defaultCancelFrame,
  } = options;

  const root: HTMLElement | Document | null =
    options.root ??
    (typeof document !== "undefined"
      ? (document.body ?? document.documentElement)
      : null);

  let disposed = false;
  let overlapped = false;
  let overlapCount = 0;
  let hiddenByCoordinator = false;
  let generation = 0;
  let pendingFrame: number | null = null;

  function clearPendingFrame(): void {
    if (pendingFrame !== null) {
      cancelFrame(pendingFrame);
      pendingFrame = null;
    }
  }

  function enterOverlap(targetRect: OverlapRect): void {
    overlapped = true;
    const currentGen = ++generation;
    onOverlapChange?.(true);

    const fallbackDim = rectDimensions(targetRect);
    const fallbackPlaceholder: BrowserOverlayPlaceholder = {
      dataUrl: null,
      width: Math.max(1, Math.round(fallbackDim.width)),
      height: Math.max(1, Math.round(fallbackDim.height)),
    };

    let capturePromise: Promise<BrowserScreenshotResult>;
    try {
      capturePromise = Promise.resolve(captureScreenshot());
    } catch (reason) {
      capturePromise = Promise.reject(reason);
    }

    void capturePromise
      .then(
        (result): BrowserOverlayPlaceholder => {
          if (result.status === "captured") {
            return {
              dataUrl: result.dataUrl,
              width: result.width,
              height: result.height,
            };
          }
          return fallbackPlaceholder;
        },
        () => fallbackPlaceholder,
      )
      .then((placeholder) => {
        if (disposed || generation !== currentGen || !overlapped) {
          return;
        }
        // Paint the still placeholder first, then hide the live native view on
        // the next animation frame so the user never sees a blank flash.
        onPlaceholderChange(placeholder);
        clearPendingFrame();
        pendingFrame = scheduleFrame(() => {
          pendingFrame = null;
          if (disposed || generation !== currentGen || !overlapped) {
            return;
          }
          hiddenByCoordinator = true;
          void Promise.resolve(setVisible(false)).catch(() => {});
        });
      });
  }

  function exitOverlap(): void {
    overlapped = false;
    const currentGen = ++generation;
    clearPendingFrame();
    onOverlapChange?.(false);

    if (hiddenByCoordinator) {
      hiddenByCoordinator = false;
      void Promise.resolve(setVisible(true))
        .catch(() => {})
        .finally(() => {
          if (!disposed && !overlapped && generation === currentGen) {
            onPlaceholderChange(null);
          }
        });
    } else {
      // Closed before the live view was ever hidden (e.g., rapid open/close
      // during capture or before the hide animation frame fired).
      onPlaceholderChange(null);
    }
  }

  function checkNow(): void {
    if (disposed || !root) return;

    const targetRect = getTargetRect();
    const matches = targetRect
      ? findOverlappingOverlays(root, targetRect, ignoreContainer?.())
      : [];
    overlapCount = matches.length;

    if (overlapCount > 0 && !overlapped && targetRect) {
      enterOverlap(targetRect);
    } else if (overlapCount === 0 && overlapped) {
      exitOverlap();
    }
  }

  let observer: MutationObserver | null = null;
  if (root && typeof MutationObserver !== "undefined") {
    observer = new MutationObserver(() => {
      checkNow();
    });
    observer.observe(root, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: OBSERVED_ATTRIBUTES,
    });
  }

  const handleViewportChange = () => {
    checkNow();
  };

  if (typeof window !== "undefined") {
    window.addEventListener("resize", handleViewportChange);
    window.addEventListener("scroll", handleViewportChange, true);
  }

  // Evaluate immediately in case an overlay is already open when the tab mounts.
  checkNow();

  return {
    checkNow,
    isOverlapped: () => overlapped,
    getOverlapCount: () => overlapCount,
    dispose: () => {
      if (disposed) return;
      disposed = true;
      ++generation;
      clearPendingFrame();
      observer?.disconnect();
      observer = null;
      if (typeof window !== "undefined") {
        window.removeEventListener("resize", handleViewportChange);
        window.removeEventListener("scroll", handleViewportChange, true);
      }
      if (overlapped || hiddenByCoordinator) {
        overlapped = false;
        overlapCount = 0;
        hiddenByCoordinator = false;
        onPlaceholderChange(null);
      }
    },
  };
}
