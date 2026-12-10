import {
  useLayoutEffect,
  useRef,
  type FocusEvent,
  type RefObject,
} from "react";
import { revealInDetail } from "./detail-scroll";

/** Expand a clipped report or update before revealing its focused link. */
export function useClampedFocus(
  bodyRef: RefObject<HTMLDivElement | null>,
  clamped: boolean,
  expand: () => void,
) {
  const focusAfterExpand = useRef<HTMLElement | null>(null);
  useLayoutEffect(() => {
    const target = focusAfterExpand.current;
    const body = bodyRef.current;
    if (clamped || !target || !body) return;
    focusAfterExpand.current = null;
    if (target !== body.ownerDocument.activeElement) return;

    const scroller = body.closest<HTMLElement>(".detail-scroll");
    if (!scroller) return;
    const item = target.getBoundingClientRect();
    const bounds = scroller.getBoundingClientRect();
    if (item.top < bounds.top || item.bottom > bounds.bottom) {
      // The focused link may be inside a horizontally scrolling table.
      revealInDetail(body, item);
    }
  }, [bodyRef, clamped]);

  return ({ currentTarget, target }: FocusEvent<HTMLDivElement>) => {
    if (!clamped || !currentTarget.contains(target)) return;
    // The browser can scroll the clamped body before the focus event arrives.
    if (
      currentTarget.scrollTop > 0 ||
      target.getBoundingClientRect().bottom >
        currentTarget.getBoundingClientRect().bottom
    ) {
      focusAfterExpand.current = target;
      currentTarget.scrollTop = 0;
      expand();
    }
  };
}
