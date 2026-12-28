import type { PointerEvent as ReactPointerEvent } from "react";

/** How much the page around an element is zoomed, so a pointer's distance and a transform agree. */
export const zoomOf = (element: HTMLElement) =>
  element.getBoundingClientRect().width / element.offsetWidth || 1;

/** A drag starts after 5 px and ends on release. Escape puts everything back. A plain click stays a click. */
export function dragFrom(
  event: ReactPointerEvent,
  {
    move,
    end,
  }: {
    move: (at: { x: number; y: number; dx: number; dy: number }) => void;
    end: (keep: boolean) => void;
  },
) {
  if (event.button !== 0) return;
  const from = { x: event.clientX, y: event.clientY };
  let started = false;
  const over = (next: PointerEvent) => {
    const dx = next.clientX - from.x;
    const dy = next.clientY - from.y;
    if (!started && Math.hypot(dx, dy) < 5) return;
    if (!started) {
      started = true;
      document.documentElement.dataset.wfDragging = "";
      getSelection()?.removeAllRanges();
    }
    move({ x: next.clientX, y: next.clientY, dx, dy });
  };
  const stop = (keep: boolean) => {
    removeEventListener("pointermove", over);
    removeEventListener("pointerup", drop);
    removeEventListener("pointercancel", cancel);
    removeEventListener("keydown", escape, true);
    delete document.documentElement.dataset.wfDragging;
    if (!started) return;
    // The release of a drag is not a click on what it ends over.
    const swallow = (click: MouseEvent) => {
      click.stopPropagation();
      click.preventDefault();
    };
    addEventListener("click", swallow, { capture: true, once: true });
    setTimeout(() => removeEventListener("click", swallow, true));
    end(keep);
  };
  const drop = () => stop(true);
  const cancel = () => stop(false);
  const escape = (key: KeyboardEvent) => {
    if (key.key !== "Escape") return;
    key.stopPropagation();
    cancel();
  };
  addEventListener("pointermove", over);
  addEventListener("pointerup", drop);
  addEventListener("pointercancel", cancel);
  addEventListener("keydown", escape, true);
}

type Place = { start: number; size: number };

/**
 * Where a lifted item lands. A neighbor steps aside once the lifted item's middle reaches
 * its near edge. A new item (`from` -1) goes by the middles.
 */
export const landing = (places: Place[], from: number, middle: number) =>
  places.reduce(
    (count, { start, size }, index) =>
      index !== from &&
      (from < 0 ? start + size / 2 : index < from ? start + size : start) <
        middle
        ? count + 1
        : count,
    0,
  );

/** How far each item steps aside while one is lifted. */
export const aside = (index: number, from: number, to: number, size: number) =>
  index > from && index <= to ? -size : index < from && index >= to ? size : 0;

export function moved<T>(items: T[], from: number, to: number): T[] {
  const next = [...items];
  next.splice(to, 0, ...next.splice(from, 1));
  return next;
}
