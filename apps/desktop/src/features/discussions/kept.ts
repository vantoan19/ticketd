/**
 * Unsent words and the chosen recipient, kept for this session so they survive opening
 * the Chat and coming back.
 */
import { useState } from "react";

const kept = new Map<string, unknown>();

export function forgetKept() {
  kept.clear();
}

export function useKept<T>(key: string, initial: T) {
  const [, redraw] = useState(0);
  const value = kept.has(key) ? (kept.get(key) as T) : initial;
  const set = (next: T) => {
    kept.set(key, next);
    redraw((count) => count + 1);
  };
  return [value, set] as const;
}
