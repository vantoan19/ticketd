import {
  useLayoutEffect,
  useRef,
  type FocusEvent,
  type RefObject,
} from "react";

export type RevealClampedFocus = (
  body: HTMLDivElement,
  target: HTMLElement,
) => void;

/** Expand clipped content before asking its container to reveal the focused item. */
export function useClampedFocus(
  bodyRef: RefObject<HTMLDivElement | null>,
  clamped: boolean,
  expand: () => void,
  revealFocused?: RevealClampedFocus,
) {
  const focusAfterExpand = useRef<HTMLElement | null>(null);
  useLayoutEffect(() => {
    const target = focusAfterExpand.current;
    const body = bodyRef.current;
    if (clamped || !target || !body) return;
    focusAfterExpand.current = null;
    if (target === body.ownerDocument.activeElement)
      revealFocused?.(body, target);
  }, [bodyRef, clamped, revealFocused]);

  if (!revealFocused) return;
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
