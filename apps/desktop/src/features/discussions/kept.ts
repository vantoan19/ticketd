/**
 * Unsent words and the chosen recipient, kept for this session so they survive opening
 * the Chat and coming back.
 */
import { useCallback, useRef, useSyncExternalStore } from "react";

const kept = new Map<string, unknown>();
const listeners = new Set<() => void>();

function publish() {
  for (const listener of listeners) listener();
}

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};

export function forgetKept() {
  kept.clear();
  publish();
}

/** Empties a box once its words are saved, but not of what was typed since. */
export const unlessSent = (words: string) => (now: string) =>
  now.trim() === words ? "" : now;

/** The setter answers with what is kept now. */
export function useKept<T>(key: string, initial: T) {
  // The same words can be on screen twice, such as in a page and a kept tab.
  const stored = useSyncExternalStore(subscribe, () => kept.get(key));
  const first = useRef(initial);
  const value = kept.has(key) ? (stored as T) : initial;
  const set = useCallback(
    (next: T | ((now: T) => T)): T => {
      const now = kept.has(key) ? (kept.get(key) as T) : first.current;
      const value = next instanceof Function ? next(now) : next;
      kept.set(key, value);
      publish();
      return value;
    },
    [key],
  );
  return [value, set] as const;
}
