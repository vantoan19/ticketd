import { useCallback, useLayoutEffect, useRef } from "react";
import { skip, usePagedRead, useRead } from "@/lib/workspace-reads";
import { FEED_PAGE, planFeedRead, planRecordRead } from "../plan-reads";

export { FEED_PAGE };

/**
 * One Plan's record through the shared workspace reads. A failed re-read keeps
 * the record already known and exposes `failure` + `reload`.
 */
export function usePlanRecord(planId: string, active = true) {
  const result = useRead(planRecordRead, planId ? planId : skip, { active });
  const retryRef = useRef(result.retry);
  useLayoutEffect(() => {
    retryRef.current = result.retry;
  });
  const reload = useCallback(() => {
    void retryRef.current();
  }, []);
  return {
    record: planId ? (result.value ?? null) : null,
    failure: planId ? result.failure : null,
    loading: planId
      ? result.status === "loading" && result.value === undefined
      : false,
    reload,
  };
}

/**
 * The Plan's Activity feed: authored updates, or updates and automatic events.
 * Shares one entry per `(planId, updatesOnly)` so Plan Overview can start the
 * feed in the same tick as the Plan view and record.
 */
export function usePlanFeed(
  planId: string,
  updatesOnly: boolean,
  active = true,
) {
  const result = usePagedRead(
    planFeedRead,
    planId ? { planId, updatesOnly } : skip,
    { active },
  );
  const retryRef = useRef(result.retry);
  const moreRef = useRef(result.showMore);
  useLayoutEffect(() => {
    retryRef.current = result.retry;
    moreRef.current = result.showMore;
  });
  const reload = useCallback(() => {
    void retryRef.current();
  }, []);
  const showMore = useCallback(() => {
    void moreRef.current();
  }, []);
  return {
    entries: planId ? (result.value ?? null) : null,
    failure: planId ? result.failure : null,
    loading: planId
      ? result.status === "loading" && result.value === undefined
      : false,
    more: planId ? result.more : false,
    loadingMore: planId ? result.loadingMore : false,
    showMore,
    reload,
  };
}
