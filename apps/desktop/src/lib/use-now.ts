import { useSyncExternalStore } from "react";

let now = Date.now();
let timer: ReturnType<typeof setInterval> | undefined;
const listeners = new Set<() => void>();
function subscribe(listener: () => void) {
  listeners.add(listener);
  if (!timer) {
    now = Date.now();
    timer = setInterval(() => {
      now = Date.now();
      for (const notify of listeners) notify();
    }, 60_000);
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0) {
      clearInterval(timer);
      timer = undefined;
    }
  };
}
/** One minute tick for every relative timestamp in the workspace. */
export function useNow(): number {
  return useSyncExternalStore(subscribe, () => now);
}

/** Reads something off the same tick; renders again only when it changes. */
export function useNowSelector<T>(select: (now: number) => T): T {
  return useSyncExternalStore(subscribe, () => select(now));
}
