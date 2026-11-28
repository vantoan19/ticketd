import { useCallback, useEffect, useLayoutEffect, useRef } from "react";
import { windowQuittingEvent } from "@/lib/api/window";
import { loadPreferences, setPreference } from "@/lib/preferences";

function rememberLastLook(id: string, time: number | undefined) {
  if (time === undefined) return;
  const { planLastLook } = loadPreferences();
  if (time <= Date.parse(planLastLook[id] ?? "")) return;
  setPreference("planLastLook", {
    ...planLastLook,
    [id]: new Date(time).toISOString(),
  });
}

export type ReportPlanActivity = (
  planId: string,
  cutoff: number,
  firstVisit: boolean,
) => void;

/** Keep the Overview's cutoff for this visit across the Plan's other views. */
export function usePlanLastLook(visiblePlan: string) {
  const previous = useRef("");
  const seen = useRef(new Map<string, number>());
  useLayoutEffect(() => {
    const left = previous.current;
    previous.current = visiblePlan;
    // A hidden workspace remains mounted. StrictMode also replays effects, so
    // an effect cleanup does not tell us whether the person left the Plan.
    if (left && left !== visiblePlan) {
      rememberLastLook(left, seen.current.get(left));
      seen.current.delete(left);
    }
  }, [visiblePlan]);

  useEffect(() => {
    function leavingPage() {
      const id = previous.current;
      if (id) rememberLastLook(id, seen.current.get(id));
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
