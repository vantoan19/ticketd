/**
 * Unsent words and the chosen recipient, kept for this session so they survive opening
 * the Chat and coming back.
 */
import { useCallback, useRef, useState } from "react";

const kept = new Map<string, unknown>();

export function forgetKept() {
  kept.clear();
}

/** Empties a box once its words are saved, but not of what was typed since. */
export const unlessSent = (words: string) => (now: string) =>
  now.trim() === words ? "" : now;

/** The setter answers with what is kept now. */
export function useKept<T>(key: string, initial: T) {
  const [, redraw] = useState(0);
  const first = useRef(initial);
  const value = kept.has(key) ? (kept.get(key) as T) : initial;
  const set = useCallback(
    (next: T | ((now: T) => T)): T => {
      const now = kept.has(key) ? (kept.get(key) as T) : first.current;
      const value = next instanceof Function ? next(now) : next;
      kept.set(key, value);
      redraw((count) => count + 1);
      return value;
    },
    [key],
  );
  return [value, set] as const;
}
