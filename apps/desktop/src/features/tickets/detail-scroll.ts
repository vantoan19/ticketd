export const QUIET_SCROLL_HIDE_MS = 700;

/** The nearest ancestor that actually scrolls: the document column, the rail,
 * or the whole detail when the rail sits below the document. */
export function scrollParent(target: HTMLElement): HTMLElement | null {
  for (let node = target.parentElement; node; node = node.parentElement) {
    const overflow = getComputedStyle(node).overflowY;
    if (overflow === "auto" || overflow === "scroll") return node;
  }
  return null;
}

/** Auto-fade quiet scrollbar marker (`is-scrolling`) while a scroller moves. */
export function attachQuietScroll(
  scroller: HTMLElement,
  hideAfterMs = QUIET_SCROLL_HIDE_MS,
): () => void {
  let timer: ReturnType<typeof setTimeout> | null = null;
  const onScroll = () => {
    scroller.classList.add("is-scrolling");
    if (timer !== null) clearTimeout(timer);
    timer = setTimeout(() => {
      timer = null;
      scroller.classList.remove("is-scrolling");
    }, hideAfterMs);
  };
  scroller.addEventListener("scroll", onScroll, { passive: true });
  return () => {
    scroller.removeEventListener("scroll", onScroll);
    if (timer !== null) clearTimeout(timer);
    scroller.classList.remove("is-scrolling");
  };
}

/** Reveal a target without moving the list, headers, or outer workspace. */
export function revealInDetail(
  target: HTMLElement,
  rect?: DOMRect,
  topOffset?: number,
) {
  const detail = target.closest<HTMLElement>(".detail-scroll");
  if (!detail) return;
  const scroller = scrollParent(target) ?? detail;
  const bounds = scroller.getBoundingClientRect();
  const item = rect ?? target.getBoundingClientRect();
  const offset =
    topOffset ?? Math.max(0, (scroller.clientHeight - item.height) / 2);
  scroller.scrollTop += item.top - bounds.top - offset;
}

export function revealFocusedInDetail(body: HTMLElement, target: HTMLElement) {
  const scroller = body.closest<HTMLElement>(".detail-scroll");
  if (!scroller) return;
  const item = target.getBoundingClientRect();
  const bounds = scroller.getBoundingClientRect();
  if (item.top < bounds.top || item.bottom > bounds.bottom) {
    // Start from the body so a horizontally scrolling table cannot intercept the reveal.
    revealInDetail(body, item);
  }
}

/** Scroll smoothly inside `.detail-scroll` while respecting reduced-motion settings. */
export function scrollDetailToElement(
  scroller: HTMLElement,
  target: HTMLElement,
  topOffset: number,
) {
  const delta =
    target.getBoundingClientRect().top -
    scroller.getBoundingClientRect().top -
    topOffset;
  const nextTop = Math.max(0, scroller.scrollTop + delta);
  const reduceMotion =
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  if (!reduceMotion && typeof scroller.scrollTo === "function") {
    try {
      scroller.scrollTo({ top: nextTop, behavior: "smooth" });
      return;
    } catch {
      // jsdom does not implement smooth options cleanly on all elements.
    }
  }
  scroller.scrollTop = nextTop;
}

const activityAnchors = new WeakMap<HTMLElement, () => boolean>();

/** While Activity holds the visible item, its anchor also owns card resizes. */
export function keepActivityAnchor(
  scroller: HTMLElement,
  restore: () => boolean,
) {
  activityAnchors.set(scroller, restore);
  return () => {
    if (activityAnchors.get(scroller) === restore)
      activityAnchors.delete(scroller);
  };
}

export function restoreActivityAnchor(scroller: HTMLElement) {
  return activityAnchors.get(scroller)?.() ?? false;
}
