import { useCallback, useEffect, useRef, useState } from "react";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { plansClient } from "@/lib/api/plans";
import type { PlanFeedEntry, PlanRecord } from "@/lib/api/plan-records";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { useVisible } from "@/lib/workspace-reads";

/** A loading state shows its skeleton only when the read is slower than this. */
const SKELETON_DELAY_MS = 300;
export const FEED_PAGE = 20;
/** The most entries the backend returns for one read of the feed. */
const FEED_READ_MAX = 100;

/** True once `waiting` has been true for the delay: quick reads never flash a skeleton. */
export function useSlow(waiting: boolean, delay = SKELETON_DELAY_MS) {
  const [elapsed, setElapsed] = useState(false);
  if (!waiting && elapsed) setElapsed(false);
  useEffect(() => {
    if (!waiting) return;
    const timer = window.setTimeout(() => setElapsed(true), delay);
    return () => window.clearTimeout(timer);
  }, [waiting, delay]);
  return waiting && elapsed;
}

type Loaded<T> = {
  key: string;
  value: T | null;
  failure: FailureDescription | null;
};

/**
 * One Plan's record, read again whenever the Workspace changes (UI and CLI
 * writes). A failed read keeps the record already known and says so.
 */
export function usePlanRecord(planId: string) {
  const version = useWorkspaceChange();
  const visible = useVisible();
  const [attempt, setAttempt] = useState(0);
  const [loaded, setLoaded] = useState<Loaded<PlanRecord> | null>(null);
  useEffect(() => {
    if (!visible) return;
    let current = true;
    plansClient.record(planId).then(
      (record) => {
        if (current) setLoaded({ key: planId, value: record, failure: null });
      },
      (reason: unknown) => {
        if (current)
          setLoaded((previous) => ({
            key: planId,
            value: previous?.key === planId ? previous.value : null,
            failure: describeFailure(reason, "load this Plan's record"),
          }));
      },
    );
    return () => {
      current = false;
    };
  }, [planId, version, attempt, visible]);
  const reload = useCallback(() => setAttempt((count) => count + 1), []);
  const own = loaded?.key === planId ? loaded : null;
  return {
    record: own?.value ?? null,
    failure: own?.failure ?? null,
    loading: own === null,
    reload,
  };
}

/**
 * The Activity feed: authored updates, or updates and automatic events. It
 * reads the pages shown so far again on every Workspace change, and keeps what
 * it has when a read fails.
 */
export function usePlanFeed(planId: string, updatesOnly: boolean) {
  const version = useWorkspaceChange();
  const visible = useVisible();
  const [attempt, setAttempt] = useState(0);
  const [limit, setLimit] = useState(FEED_PAGE);
  const key = `${planId}:${updatesOnly}`;
  const [loaded, setLoaded] = useState<Loaded<PlanFeedEntry[]> | null>(null);
  const [previousKey, setPreviousKey] = useState(key);
  if (previousKey !== key) {
    setPreviousKey(key);
    setLimit(FEED_PAGE);
  }
  const requested = useRef(0);
  useEffect(() => {
    if (!visible) return;
    let current = true;
    const turn = (requested.current += 1);
    // Read in pages the backend accepts, so "Show more" can pass its 100-entry limit.
    const pages: Promise<PlanFeedEntry[]>[] = [];
    for (let offset = 0; offset < limit; offset += FEED_READ_MAX)
      pages.push(
        plansClient.recordFeed(
          planId,
          Math.min(FEED_READ_MAX, limit - offset),
          offset,
          updatesOnly,
        ),
      );
    Promise.all(pages)
      .then((chunks) => chunks.flat())
      .then(
        (entries) => {
          if (current && turn === requested.current)
            setLoaded({ key, value: entries, failure: null });
        },
        (reason: unknown) => {
          if (current && turn === requested.current)
            setLoaded((previous) => ({
              key,
              value: previous?.key === key ? previous.value : null,
              failure: describeFailure(reason, "load this Plan's activity"),
            }));
        },
      );
    return () => {
      current = false;
    };
  }, [planId, updatesOnly, key, limit, version, attempt, visible]);
  const reload = useCallback(() => setAttempt((count) => count + 1), []);
  const own = loaded?.key === key ? loaded : null;
  const entries = own?.value ?? null;
  return {
    entries,
    failure: own?.failure ?? null,
    loading: own === null,
    more: entries !== null && entries.length >= limit,
    showMore: () => setLimit((count) => count + FEED_PAGE),
    reload,
  };
}
