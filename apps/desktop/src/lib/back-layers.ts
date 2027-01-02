import {
  createContext,
  createElement,
  use,
  useEffect,
  useEffectEvent,
  type ReactNode,
} from "react";
import { HiddenContext } from "@/lib/workspace-reads/visibility-context";

/**
 * What Back closes before it leaves the place: a view that is open on top of its
 * own screen, such as a sub-agent's view over its Chat. The foremost layer goes
 * first. The module is per window, like the history it serves.
 */
const layers: Array<{
  close: () => void;
  rank: number;
  away: () => boolean;
}> = [];

const AwayContext = createContext(false);

/**
 * Marks a view that stays mounted while another is in its place, such as a tab or
 * a page kept for the way back. What is open in it takes no Back until it is seen.
 */
export function OutOfSight({
  when,
  children,
}: {
  when: boolean;
  children: ReactNode;
}) {
  const outer = use(AwayContext);
  return createElement(AwayContext, { value: outer || when }, children);
}

/** Whether this view is mounted and not seen. */
export function useOutOfSight() {
  const away = use(AwayContext);
  const hidden = use(HiddenContext);
  return away || hidden;
}

/**
 * Where a layer stands, whenever it was opened: a column over its view closes
 * before what is open in the view, and the way back to a list after it.
 */
export const LAYER = { leave: -1, view: 0, column: 1 } as const;

/**
 * Close the foremost layer: the highest rank, and of those the latest. With
 * `rank`, only one of that rank. False when none is open, and Back moves on.
 */
export function closeBackLayer(rank?: number): boolean {
  let top: (typeof layers)[number] | undefined;
  for (const layer of layers)
    if (
      !layer.away() &&
      (rank === undefined || layer.rank === rank) &&
      (!top || layer.rank >= top.rank)
    )
      top = layer;
  if (!top) return false;
  top.close();
  return true;
}

/** Register `close` as a layer while `open` is true. */
export function useBackLayer(
  open: boolean,
  close: () => void,
  rank: number = LAYER.view,
) {
  const run = useEffectEvent(close);
  // Read as Back is pressed, so a view seen again keeps its place among the layers.
  const unseen = useOutOfSight();
  const away = useEffectEvent(() => unseen);
  useEffect(() => {
    if (!open) return;
    const layer = { close: () => run(), rank, away: () => away() };
    layers.push(layer);
    return () => {
      const at = layers.lastIndexOf(layer);
      if (at >= 0) layers.splice(at, 1);
    };
  }, [open, rank]);
}
