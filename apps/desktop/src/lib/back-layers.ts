import { useEffect, useEffectEvent } from "react";

/**
 * What Back closes before it leaves the place: a view that is open on top of its
 * own screen, such as a sub-agent's view over its Chat. The foremost layer goes
 * first. The module is per window, like the history it serves.
 */
const layers: Array<() => void> = [];

/** Close the foremost layer. False when none is open, and Back moves on. */
export function closeBackLayer(): boolean {
  const top = layers.at(-1);
  if (!top) return false;
  top();
  return true;
}

/** Register `close` as a layer while `open` is true. */
export function useBackLayer(open: boolean, close: () => void) {
  const run = useEffectEvent(close);
  useEffect(() => {
    if (!open) return;
    const layer = () => run();
    layers.push(layer);
    return () => {
      const at = layers.lastIndexOf(layer);
      if (at >= 0) layers.splice(at, 1);
    };
  }, [open]);
}
