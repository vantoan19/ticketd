/**
 * What a control shows on the live page before it is let go, and which part to
 * outline. A store of its own, so that a moving slider draws nothing on the canvas.
 */
import { createContext } from "react";

export type TweakPreview = {
  /** The value being turned, which the draft does not hold yet. */
  turning: { file: string; variable: string; value: string } | null;
  /** The property whose part is outlined. */
  marked: { file: string; variable: string } | null;
};

export function createTweakStore() {
  let state: TweakPreview = { turning: null, marked: null };
  const listeners = new Set<() => void>();
  return {
    get: () => state,
    set: (change: Partial<TweakPreview>) => {
      state = { ...state, ...change };
      for (const listener of listeners) listener();
    },
    subscribe: (listener: () => void) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}
export type TweakStore = ReturnType<typeof createTweakStore>;

export const TweakContext = createContext<TweakStore | null>(null);
