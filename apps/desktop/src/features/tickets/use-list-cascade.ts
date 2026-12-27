import { useCallback, useState } from "react";
import { useWaitingDelay } from "@/lib/waiting";

/**
 * Whether the list's rows should fade up top first: when the list replaces the
 * Board, or replaces loading placeholders that were shown. A read that ended
 * inside the loading delay never showed any, so its rows just appear (or, at a
 * launch, arrive with the page). The cascade is one-shot. The list takes the
 * flag as it mounts and hands it back with `done`, so a row that arrives later
 * opens its own space instead of waiting behind the cascade.
 */
export function useListCascade(
  layout: "list" | "board",
  waiting: boolean,
  resetKey?: unknown,
  { immediateInitial = false }: { immediateInitial?: boolean } = {},
) {
  const [coldInitial, setColdInitial] = useState(
    () => immediateInitial && waiting,
  );
  const [seen, setSeen] = useState({
    layout,
    waiting,
    shown: immediateInitial && waiting,
    resetKey,
  });
  const [cascade, setCascade] = useState(false);
  const shown = useWaitingDelay(waiting, resetKey);
  const activeColdInitial =
    coldInitial && waiting && seen.resetKey === resetKey;
  if (coldInitial && !activeColdInitial) {
    setColdInitial(false);
  }
  const showPlaceholders = activeColdInitial || shown;
  if (
    seen.layout !== layout ||
    seen.waiting !== waiting ||
    seen.shown !== showPlaceholders ||
    seen.resetKey !== resetKey
  ) {
    setSeen({ layout, waiting, shown: showPlaceholders, resetKey });
    if (
      (seen.layout === "board" && layout === "list") ||
      (seen.waiting && !waiting && seen.shown)
    )
      setCascade(true);
  }
  const done = useCallback(() => setCascade(false), []);
  return {
    cascade,
    done,
    showPlaceholders,
    continuousPlaceholders: activeColdInitial,
  };
}
