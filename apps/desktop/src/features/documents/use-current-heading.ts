import { useCallback, useEffect, useRef, useState } from "react";
import {
  currentHeading,
  type OutlineHeading,
} from "@/features/markdown/outline";
import { readingScrollBehavior } from "./reading-scroll";

/** How far below the top of the column the reading line sits, in px. A heading brought to the top (24px) is above it. */
export const READING_LINE = 48;

/** The rendered heading with this anchor inside `scroller`. */
export function headingElement(
  scroller: ParentNode,
  id: string,
): HTMLElement | null {
  return scroller.querySelector<HTMLElement>(`[id="${id}"]`);
}

/**
 * The current heading while `scroller` scrolls (the last heading above the
 * reading line), and `goTo`, which brings a heading to the top. Shared by every
 * view of the outline.
 *
 * A heading that was chosen counts as current at once and stays so on the way
 * there, so the outline does not flicker through the sections it passes. The
 * hold ends when the scroll arrives, ends, or the reader scrolls themselves.
 */
export function useCurrentHeading(
  scroller: HTMLElement | null,
  headings: readonly OutlineHeading[],
  /** Sections folded away: their headings are not on the page, and a fold moves the rest. */
  folded?: ReadonlySet<string>,
  introFolded?: ReadonlySet<string>,
) {
  const [live, setLive] = useState<string | null>(null);
  const [chosen, setChosen] = useState<string | null>(null);
  const held = useRef<string | null>(null);
  const endJump = useCallback(() => {
    held.current = null;
    setChosen(null);
  }, []);
  useEffect(() => {
    if (!scroller || headings.length === 0) return;
    const elements: (HTMLElement | null)[] = headings.map((heading) =>
      headingElement(scroller, heading.id),
    );
    let cached: { id: string; top: number }[] | null = null;
    let cachedMonotonic = true;
    let cachedScrollHeight = -1;

    const resolveElement = (index: number): HTMLElement | null => {
      let element = elements[index] ?? null;
      if (!element || !element.isConnected) {
        element = headingElement(scroller, headings[index]!.id);
        elements[index] = element;
      }
      return element;
    };

    const rebuildCache = () => {
      const top = scroller.getBoundingClientRect().top;
      const scrollTop = scroller.scrollTop;
      const next: { id: string; top: number }[] = [];
      let monotonic = true;
      let previousTop = Number.NEGATIVE_INFINITY;
      for (let i = 0; i < headings.length; i++) {
        const element = resolveElement(i);
        if (!element || element.closest("[hidden]")) continue;
        const offset = element.getBoundingClientRect().top - top + scrollTop;
        if (offset < previousTop) monotonic = false;
        previousTop = offset;
        next.push({ id: headings[i]!.id, top: offset });
      }
      cached = next;
      cachedMonotonic = monotonic;
      cachedScrollHeight = scroller.scrollHeight;
    };

    const measure = () => {
      let id: string | null;
      // Use cached content-space offsets + binary search when real layout exists;
      // fall back to live DOM measurement in jsdom where layout heights are 0.
      if (scroller.scrollHeight > 0 && scroller.clientHeight > 0) {
        if (cached === null || scroller.scrollHeight !== cachedScrollHeight) {
          rebuildCache();
        }
        const entries = cached!;
        const threshold = scroller.scrollTop + READING_LINE;
        if (entries.length === 0) {
          id = headings[0]?.id ?? null;
        } else if (cachedMonotonic) {
          let lo = 0;
          let hi = entries.length;
          while (lo < hi) {
            const mid = (lo + hi) >>> 1;
            if (entries[mid]!.top <= threshold) lo = mid + 1;
            else hi = mid;
          }
          id = lo > 0 ? entries[lo - 1]!.id : (headings[0]?.id ?? null);
        } else {
          let found: string | null = headings[0]?.id ?? null;
          for (const entry of entries) {
            if (entry.top <= threshold) found = entry.id;
          }
          id = found;
        }
      } else {
        const top = scroller.getBoundingClientRect().top;
        const offsets = headings.map((_, i) => {
          const element = resolveElement(i);
          return element && !element.closest("[hidden]")
            ? element.getBoundingClientRect().top - top
            : Number.POSITIVE_INFINITY;
        });
        const index = currentHeading(offsets, READING_LINE);
        id = index === null ? null : (headings[index]?.id ?? null);
      }
      setLive(id);
      if (held.current !== null && held.current === id) endJump();
    };
    const release = () => {
      endJump();
      measure();
    };
    measure();
    let observer: ResizeObserver | null = null;
    if (typeof ResizeObserver !== "undefined") {
      observer = new ResizeObserver(() => {
        cached = null;
        if (scroller.scrollHeight > 0 && scroller.clientHeight > 0) measure();
      });
      observer.observe(scroller);
      if (scroller.firstElementChild) {
        observer.observe(scroller.firstElementChild);
      }
    }
    scroller.addEventListener("scroll", measure, { passive: true });
    scroller.addEventListener("scrollend", release);
    for (const type of ["wheel", "touchstart", "keydown", "pointerdown"])
      scroller.addEventListener(type, release, { passive: true });
    return () => {
      observer?.disconnect();
      scroller.removeEventListener("scroll", measure);
      scroller.removeEventListener("scrollend", release);
      for (const type of ["wheel", "touchstart", "keydown", "pointerdown"])
        scroller.removeEventListener(type, release);
    };
  }, [scroller, headings, folded, introFolded, endJump]);
  const goTo = useCallback(
    (id: string) => {
      if (!scroller) return;
      held.current = id;
      setChosen(id);
      headingElement(scroller, id)?.scrollIntoView({
        block: "start",
        behavior: readingScrollBehavior(),
      });
    },
    [scroller],
  );
  const current = chosen ?? live;
  return {
    current: headings.some((heading) => heading.id === current)
      ? current
      : (headings[0]?.id ?? null),
    goTo,
    endJump,
  };
}
