import { useCallback } from "react";
import { skip, usePagedRead, useRead } from "@/lib/workspace-reads";
import { FEED_PAGE, planFeedRead, planRecordRead } from "../plan-reads";

export { FEED_PAGE };

/**
 * One Plan's record through the shared workspace reads. A failed re-read keeps
 * the record already known and exposes `failure` + `reload`.
 */
export function usePlanRecord(planId: string, active = true) {
  const result = useRead(planRecordRead, planId ? planId : skip, { active });
  const retryRecord = result.retry;
  const reload = useCallback(() => {
    void retryRecord();
  }, [retryRecord]);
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
  const retryFeed = result.retry;
  const showMoreFeed = result.showMore;
  const reload = useCallback(() => {
    void retryFeed();
  }, [retryFeed]);
  const showMore = useCallback(() => {
    void showMoreFeed();
  }, [showMoreFeed]);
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
