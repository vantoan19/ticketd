/** The nearest ancestor that actually scrolls: the document column, the rail,
 * or the whole detail when the rail sits below the document. */
export function scrollParent(target: HTMLElement): HTMLElement | null {
  for (let node = target.parentElement; node; node = node.parentElement) {
    const overflow = getComputedStyle(node).overflowY;
    if (overflow === "auto" || overflow === "scroll") return node;
  }
  return null;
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

const activityAnchors = new WeakMap<HTMLElement, () => void>();

/** While Activity holds the visible item, its anchor also owns card resizes. */
export function keepActivityAnchor(scroller: HTMLElement, restore: () => void) {
  activityAnchors.set(scroller, restore);
  return () => {
    if (activityAnchors.get(scroller) === restore)
      activityAnchors.delete(scroller);
  };
}

export function restoreActivityAnchor(scroller: HTMLElement) {
  const restore = activityAnchors.get(scroller);
  restore?.();
  return Boolean(restore);
}
