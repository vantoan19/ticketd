import { useEffect, useRef, useState } from "react";

/** A save that settles within this time is never shown. */
export const SLOW_SAVE_MS = 2000;
/** Once shown, the status stays at least this long, so it never blinks. */
export const SLOW_SAVE_SHOWN_MS = 1000;

/**
 * Whether a pending Chat history save has lasted long enough to say so. Saves
 * settle many times a turn; showing each one made the status flicker (T-AX228).
 */
export function useSlowSave(pending: boolean): boolean {
  const [shown, setShown] = useState(false);
  const shownAt = useRef(0);
  useEffect(() => {
    if (pending === shown) return;
    const wait = pending
      ? SLOW_SAVE_MS
      : Math.max(0, shownAt.current + SLOW_SAVE_SHOWN_MS - Date.now());
    const timer = window.setTimeout(() => {
      shownAt.current = Date.now();
      setShown(pending);
    }, wait);
    return () => window.clearTimeout(timer);
  }, [pending, shown]);
  return shown;
}
