import { useSyncExternalStore } from "react";

// Whether the Overview shows a Plan's own record now. Details sits outside the
// Overview, and repeats the latest update only while the record is out of view.
const shown = new Set<string>();
const listeners = new Set<() => void>();

export function reportRecordShown(planId: string) {
  shown.add(planId);
  listeners.forEach((listener) => listener());
  return () => {
    shown.delete(planId);
    listeners.forEach((listener) => listener());
  };
}

export function useRecordShown(planId: string) {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => shown.has(planId),
  );
}
