import { useEffect, useRef } from "react";
import type { ViewerPlace } from "./viewer-place";

/** Tells the page each new place once, whichever function it passes meanwhile. */
export function useReportPlace(
  place: ViewerPlace,
  onPlace: ((place: ViewerPlace) => void) | undefined,
) {
  const report = useRef(onPlace);
  const latest = useRef(place);
  useEffect(() => {
    report.current = onPlace;
    latest.current = place;
  });
  const identity = JSON.stringify(place);
  useEffect(() => report.current?.(latest.current), [identity]);
}
