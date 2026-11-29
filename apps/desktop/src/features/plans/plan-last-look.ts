import { useCallback, useEffect, useLayoutEffect, useRef } from "react";
import { windowQuittingEvent } from "@/lib/api/window";
import { loadPreferences, setPreference } from "@/lib/preferences";

function rememberLastLook(id: string, time: number): boolean {
  const { planLastLook } = loadPreferences();
  if (time <= Date.parse(planLastLook[id] ?? "")) return true;
  return setPreference("planLastLook", {
    ...planLastLook,
    [id]: new Date(time).toISOString(),
  });
}

function saveLastLooks(seen: Map<string, number>, visiblePlan?: string) {
  for (const [id, time] of seen) {
    if (id !== visiblePlan && rememberLastLook(id, time)) seen.delete(id);
  }
}

export type ReportPlanActivity = (
  planId: string,
  cutoff: number,
  firstVisit: boolean,
) => void;

/** Keep the Overview's cutoff for this visit across the Plan's other views. */
export function usePlanLastLook(visiblePlan: string) {
  const seen = useRef(new Map<string, number>());
  useLayoutEffect(() => {
    // A hidden workspace remains mounted. StrictMode also replays effects, so
    // an effect cleanup does not tell us whether the person left the Plan.
    saveLastLooks(seen.current, visiblePlan);
  }, [visiblePlan]);

  useEffect(() => {
    function leavingPage() {
      saveLastLooks(seen.current);
    }
    window.addEventListener("pagehide", leavingPage);
    window.addEventListener(windowQuittingEvent, leavingPage);
    return () => {
      window.removeEventListener("pagehide", leavingPage);
      window.removeEventListener(windowQuittingEvent, leavingPage);
    };
  }, []);

  return useCallback<ReportPlanActivity>((planId, cutoff, firstVisit) => {
    const prior = seen.current.get(planId);
    // The first visit hides the feed. Its first answer sets the baseline,
    // so changes arriving later in that visit remain unread.
    if (prior === undefined || (!firstVisit && cutoff > prior))
      seen.current.set(planId, cutoff);
  }, []);
}
