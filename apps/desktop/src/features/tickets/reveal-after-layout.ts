type RecordedScroll = {
  top: number;
  left: number;
};

const programmaticScrolls = new WeakMap<Element, RecordedScroll>();
const activeProgrammatic = new WeakSet<Element>();

/** Record the current clamped scroll offsets set programmatically on `scroller`. */
export function markProgrammaticScroll(
  scroller: Element | null | undefined,
): void {
  if (!scroller) return;
  programmaticScrolls.set(scroller, {
    top: scroller.scrollTop,
    left: scroller.scrollLeft,
  });
}

function runProgrammaticScroll(
  scrollers: readonly HTMLElement[],
  run: () => void,
): void {
  for (const scroller of scrollers) {
    activeProgrammatic.add(scroller);
    markProgrammaticScroll(scroller);
  }
  try {
    run();
  } finally {
    for (const scroller of scrollers) {
      markProgrammaticScroll(scroller);
      activeProgrammatic.delete(scroller);
    }
  }
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(Math.max(value, min), max);
}

function isExpectedProgrammaticScroll(scroller: HTMLElement): boolean {
  const recorded = programmaticScrolls.get(scroller);
  if (!recorded) return false;
  const maxTop = Math.max(0, scroller.scrollHeight - scroller.clientHeight);
  const maxLeft = Math.max(0, scroller.scrollWidth - scroller.clientWidth);
  const expectedTop = clamp(recorded.top, 0, maxTop);
  const expectedLeft = clamp(recorded.left, 0, maxLeft);
  return (
    Math.abs(scroller.scrollTop - expectedTop) <= 2 &&
    Math.abs(scroller.scrollLeft - expectedLeft) <= 2
  );
}

const SCROLL_KEYS = new Set([
  "PageUp",
  "PageDown",
  "Home",
  "End",
  "ArrowUp",
  "ArrowDown",
  " ",
]);

/**
 * Watch for user scrolling input across `scrollers` and cancel immediately if
 * the reader wheels, touches, drags, or scrolls away from the last programmatic
 * position. A scroll key can also cancel before it moves the scroller.
 */
export function watchManualScroll(
  scrollers: readonly HTMLElement[],
  onManualScroll: () => void,
  { cancelOnScrollKey = true } = {},
): () => void {
  if (scrollers.length === 0) return () => {};
  let active = true;
  let pointerPressed = false;

  const cancel = () => {
    if (!active) return;
    active = false;
    cleanup();
    onManualScroll();
  };

  const onWheel = (event: WheelEvent) => {
    if (event.deltaY !== 0 || event.deltaX !== 0) cancel();
  };
  const onTouchMove = () => {
    cancel();
  };
  const onPointerDown = () => {
    pointerPressed = true;
  };
  const onPointerEnd = () => {
    pointerPressed = false;
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (!SCROLL_KEYS.has(event.key)) return;
    const target = event.target as HTMLElement | null;
    if (
      target &&
      (target.isContentEditable ||
        target.tagName === "INPUT" ||
        target.tagName === "TEXTAREA" ||
        target.tagName === "SELECT")
    )
      return;
    cancel();
  };
  const onScroll = (event: Event) => {
    const scroller = event.currentTarget as HTMLElement;
    if (activeProgrammatic.has(scroller)) return;
    if (pointerPressed || !isExpectedProgrammaticScroll(scroller)) {
      cancel();
    }
  };

  for (const scroller of scrollers) {
    scroller.addEventListener("wheel", onWheel, { passive: true });
    scroller.addEventListener("touchmove", onTouchMove, { passive: true });
    scroller.addEventListener("pointerdown", onPointerDown, { passive: true });
    if (cancelOnScrollKey) scroller.addEventListener("keydown", onKeyDown);
    scroller.addEventListener("scroll", onScroll, { passive: true });
  }
  window.addEventListener("pointerup", onPointerEnd, { passive: true });
  window.addEventListener("pointercancel", onPointerEnd, { passive: true });

  const cleanup = () => {
    for (const scroller of scrollers) {
      scroller.removeEventListener("wheel", onWheel);
      scroller.removeEventListener("touchmove", onTouchMove);
      scroller.removeEventListener("pointerdown", onPointerDown);
      scroller.removeEventListener("keydown", onKeyDown);
      scroller.removeEventListener("scroll", onScroll);
    }
    window.removeEventListener("pointerup", onPointerEnd);
    window.removeEventListener("pointercancel", onPointerEnd);
  };

  return cleanup;
}

type Bounds = {
  top: number;
  bottom: number;
  left: number;
  right: number;
};

function visibleBounds(scroller: HTMLElement): Bounds {
  const rect = scroller.getBoundingClientRect();
  let top = rect.top;
  const bottom = rect.top + scroller.clientHeight;
  const left = rect.left;
  const right = rect.left + scroller.clientWidth;

  if (scroller.classList.contains("ticket-scroll")) {
    const headers = scroller.querySelectorAll<HTMLElement>(
      ".ticket-group-header",
    );
    for (const header of headers) {
      const headerRect = header.getBoundingClientRect();
      if (
        headerRect.height > 0 &&
        headerRect.top <= rect.top + 1 &&
        headerRect.bottom > rect.top &&
        headerRect.bottom < bottom
      ) {
        top = Math.max(top, headerRect.bottom);
      }
    }
  }

  return { top, bottom, left, right };
}

function isTargetVisibleIn(
  target: HTMLElement,
  scroller: HTMLElement,
  inline: boolean,
): boolean {
  if (scroller.clientHeight <= 0) return true;
  const targetRect = target.getBoundingClientRect();
  const bounds = visibleBounds(scroller);
  const verticalOk =
    targetRect.height <= bounds.bottom - bounds.top
      ? targetRect.top >= bounds.top - 1 &&
        targetRect.bottom <= bounds.bottom + 1
      : targetRect.top >= bounds.top - 1 && targetRect.top < bounds.bottom - 1;
  if (!verticalOk) return false;
  if (
    inline &&
    scroller.clientWidth > 0 &&
    scroller.scrollWidth > scroller.clientWidth + 1
  ) {
    return targetRect.width <= bounds.right - bounds.left
      ? targetRect.left >= bounds.left - 1 &&
          targetRect.right <= bounds.right + 1
      : targetRect.left >= bounds.left - 1 &&
          targetRect.left < bounds.right - 1;
  }
  return true;
}

function adjustScroller(
  target: HTMLElement,
  scroller: HTMLElement,
  inline: boolean,
): boolean {
  if (scroller.clientHeight <= 0) return false;
  const targetRect = target.getBoundingClientRect();
  const bounds = visibleBounds(scroller);
  const beforeTop = scroller.scrollTop;
  const beforeLeft = scroller.scrollLeft;

  runProgrammaticScroll([scroller], () => {
    if (
      scroller.scrollHeight > scroller.clientHeight + 1 ||
      scroller.classList.contains("ticket-scroll") ||
      scroller.classList.contains("board-column-body")
    ) {
      const viewportHeight = bounds.bottom - bounds.top;
      if (targetRect.top < bounds.top - 1) {
        scroller.scrollTop += targetRect.top - bounds.top;
      } else if (
        targetRect.height <= viewportHeight &&
        targetRect.bottom > bounds.bottom + 1
      ) {
        scroller.scrollTop += targetRect.bottom - bounds.bottom;
      }
    }

    if (
      inline &&
      scroller.clientWidth > 0 &&
      scroller.scrollWidth > scroller.clientWidth + 1
    ) {
      const viewportWidth = bounds.right - bounds.left;
      if (targetRect.left < bounds.left - 1) {
        scroller.scrollLeft += targetRect.left - bounds.left;
      } else if (
        targetRect.width <= viewportWidth &&
        targetRect.right > bounds.right + 1
      ) {
        scroller.scrollLeft += targetRect.right - bounds.right;
      }
    }
  });

  const changed =
    Math.abs(scroller.scrollTop - beforeTop) > 0.5 ||
    Math.abs(scroller.scrollLeft - beforeLeft) > 0.5;
  return changed;
}

/**
 * Scroll `target` into the visible bounds of its scroll containers, confirm
 * visibility after layout settles (including `content-visibility: auto` height
 * changes and sticky `.ticket-group-header` overlap), and call `onDone` once
 * settled — or `onCancel` if the reader manually scrolls away first.
 */
export function revealAfterLayout({
  target,
  scrollers,
  inline = false,
  onDone,
  onCancel,
}: {
  target: HTMLElement;
  scrollers: readonly (HTMLElement | null | undefined)[];
  inline?: boolean;
  onDone: () => void;
  onCancel?: () => void;
}): () => void {
  const containers = scrollers.filter((node): node is HTMLElement =>
    Boolean(node),
  );
  const primary = containers[0];
  const initialRect = target.getBoundingClientRect();

  // In environments without layout geometry (such as default jsdom tests),
  // delegate directly to scrollIntoView and settle immediately.
  if (!primary || primary.clientHeight <= 0 || initialRect.height <= 0) {
    for (const scroller of containers) markProgrammaticScroll(scroller);
    target.scrollIntoView?.({
      block: "nearest",
      ...(inline && { inline: "nearest" }),
    });
    for (const scroller of containers) markProgrammaticScroll(scroller);
    onDone();
    return () => {};
  }

  let finished = false;
  let frameId = 0;
  let settledFrames = 0;
  let elapsedFrames = 0;
  let observer: ResizeObserver | null = null;
  let unwatch = () => {};

  const cleanup = () => {
    if (frameId) {
      cancelAnimationFrame(frameId);
      frameId = 0;
    }
    observer?.disconnect();
    observer = null;
    unwatch();
  };

  const complete = () => {
    if (finished) return;
    finished = true;
    cleanup();
    onDone();
  };

  const cancel = () => {
    if (finished) return;
    finished = true;
    cleanup();
    onCancel?.();
  };

  unwatch = watchManualScroll(containers, cancel);

  // Record before and after scrollIntoView so its scroll event is never treated as user input.
  runProgrammaticScroll(containers, () => {
    target.scrollIntoView?.({
      block: "nearest",
      ...(inline && { inline: "nearest" }),
    });
  });

  const scheduleCheck = () => {
    if (finished || frameId) return;
    frameId = requestAnimationFrame(tick);
  };

  const tick = () => {
    frameId = 0;
    if (finished || !target.isConnected) return;
    elapsedFrames += 1;

    let adjusted = false;
    for (const scroller of containers) {
      if (adjustScroller(target, scroller, inline)) adjusted = true;
    }

    const visibleNow = containers.every((scroller) =>
      isTargetVisibleIn(target, scroller, inline),
    );
    if (!adjusted && visibleNow) {
      settledFrames += 1;
      if (settledFrames >= 2 || elapsedFrames >= 30) {
        complete();
        return;
      }
    } else {
      settledFrames = 0;
      if (elapsedFrames >= 30 && visibleNow) {
        complete();
        return;
      }
    }

    if (elapsedFrames < 30) scheduleCheck();
  };

  if (typeof ResizeObserver !== "undefined") {
    observer = new ResizeObserver(() => {
      if (finished) return;
      settledFrames = 0;
      scheduleCheck();
    });
    observer.observe(target);
    for (const scroller of containers) {
      observer.observe(scroller);
      if (scroller.firstElementChild)
        observer.observe(scroller.firstElementChild);
    }
  }

  scheduleCheck();
  return () => {
    if (finished) return;
    finished = true;
    cleanup();
  };
}
