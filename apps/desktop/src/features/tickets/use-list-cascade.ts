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
) {
  const [seen, setSeen] = useState({ layout, waiting, shown: false });
  const [cascade, setCascade] = useState(false);
  const shown = useWaitingDelay(waiting, resetKey);
  if (
    seen.layout !== layout ||
    seen.waiting !== waiting ||
    seen.shown !== shown
  ) {
    setSeen({ layout, waiting, shown });
    if (
      (seen.layout === "board" && layout === "list") ||
      (seen.waiting && !waiting && seen.shown)
    )
      setCascade(true);
  }
  const done = useCallback(() => setCascade(false), []);
  return { cascade, done, showPlaceholders: shown };
}
