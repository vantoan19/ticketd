import { useSyncExternalStore } from "react";

/**
 * What the page on show offers the command palette. A page reports it on every visit and on
 * every step through its list, and only an open palette reads it, so it is not state of the app.
 */
export function pageCommands<T>() {
  let current: T | null = null;
  const listeners = new Set<() => void>();
  const subscribe = (listener: () => void) => {
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  };
  return {
    get: () => current,
    set(next: T | null) {
      current = next;
      for (const listener of listeners) listener();
    },
    use: () => useSyncExternalStore(subscribe, () => current),
  };
}
