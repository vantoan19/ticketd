/**
 * Unsent words and the chosen recipient, kept for this session so they survive opening
 * the Chat and coming back.
 */
import { useCallback, useSyncExternalStore } from "react";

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

export function useKept<T>(key: string, initial: T) {
  // The same words can be on screen twice, such as in a page and a kept tab.
  const stored = useSyncExternalStore(subscribe, () => kept.get(key));
  const value = kept.has(key) ? (stored as T) : initial;
  const set = useCallback(
    (next: T) => {
      kept.set(key, next);
      publish();
    },
    [key],
  );
  return [value, set] as const;
}
