import { useEffect, useState } from "react";
import type { LinkedPullRequest } from "@/lib/api/client";
import {
  listenForPullRequestObservations,
  readTicketPullRequests,
  setForegroundPullRequestTicket,
  type GithubPullRequestKey,
  type GithubPullRequestWatch,
} from "@/lib/api/github-pull-requests";
import { useVisible } from "@/lib/workspace-reads";

export function pullRequestId(key: GithubPullRequestKey) {
  return `${key.repository}#${key.number}`;
}

type Watches = Map<string, GithubPullRequestWatch>;

const empty: Watches = new Map();
const MAX_TIMEOUT_DELAY = 2_147_483_647;

function indexWatches(watches: GithubPullRequestWatch[]): Watches {
  return new Map(watches.map((watch) => [pullRequestId(watch.key), watch]));
}

function checkedLater(first: string, second: string) {
  const milliseconds = Date.parse(first) - Date.parse(second);
  if (milliseconds !== 0) return milliseconds > 0;
  // The bridge supplies UTC ISO timestamps with finer precision than Date.
  const fraction = (time: string) =>
    (time.match(/\.(\d+)Z$/)?.[1] ?? "").replace(/0+$/, "");
  return fraction(first) > fraction(second);
}

function retryDeadline(watch: GithubPullRequestWatch | undefined) {
  const problem = watch?.problem;
  return problem?.kind === "rate_limited" && problem.retry_at
    ? Date.parse(problem.retry_at)
    : Infinity;
}

function mergeConcurrentWatches(cached: Watches, refreshed: Watches) {
  const now = Date.now();
  const watches: Watches = new Map();
  let recheck = false;
  for (const id of new Set([...cached.keys(), ...refreshed.keys()])) {
    const fromCache = cached.get(id);
    const fromRefresh = refreshed.get(id);
    // A missing observation or a changed problem/account has no check time
    // that orders the invalidation. Hide the disputed result until a cache
    // read begun after both responses can verify it.
    if (!fromCache?.observation || !fromRefresh?.observation) {
      const refreshRetry = retryDeadline(fromRefresh);
      if (refreshRetry < now && refreshRetry !== retryDeadline(fromCache)) {
        // A slow refresh can return the pause that prompted our later cache read.
        if (fromCache && !fromCache.observation) watches.set(id, fromCache);
        recheck = true;
        continue;
      }
      const unavailable = fromCache?.observation
        ? fromRefresh
        : fromRefresh?.observation || fromCache?.problem
          ? fromCache
          : (fromRefresh ?? fromCache);
      if (unavailable) watches.set(id, unavailable);
      recheck ||= Boolean(fromCache?.observation || fromRefresh?.observation);
    } else if (fromCache.login !== fromRefresh.login) {
      recheck = true;
    } else if (Boolean(fromCache.problem) !== Boolean(fromRefresh.problem)) {
      watches.set(id, fromCache.problem ? fromCache : fromRefresh);
      recheck = true;
    } else {
      // The cache orders attempts even if the wall clock moves backwards.
      // A completed refresh wins a tie with its staged cache entry.
      const cacheOrder = fromCache.attempt_order;
      const refreshOrder = fromRefresh.attempt_order;
      const cachedIsNewer =
        cacheOrder != null && refreshOrder != null
          ? BigInt(cacheOrder) > BigInt(refreshOrder)
          : checkedLater(
              fromCache.observation.last_checked_at,
              fromRefresh.observation.last_checked_at,
            );
      watches.set(id, cachedIsNewer ? fromCache : fromRefresh);
    }
  }
  return { watches, recheck };
}

/** The authored rows can be displayed while GitHub is being checked. */
export function useLinkedPullRequests(
  reference: string,
  projectId: string | null,
  links: readonly LinkedPullRequest[],
) {
  const visible = useVisible();
  const [request, setRequest] = useState<{
    generation: number;
    visible: boolean;
    reason: "open" | "refresh" | "recovery";
  }>({ generation: 0, visible, reason: "open" });
  if (request.visible !== visible) {
    setRequest({ generation: request.generation + 1, visible, reason: "open" });
  }
  const identity = links.length
    ? JSON.stringify([
        reference,
        projectId,
        links.map(({ key }) => pullRequestId(key)).sort(),
      ])
    : null;
  const [result, setResult] = useState<{
    key: string;
    identity: string;
    watches: Watches;
    phase: "refreshing" | "ready" | "failed";
    now: number;
  } | null>(null);
  const activeKey =
    identity === null ? null : JSON.stringify([identity, request.generation]);
  const force = request.reason !== "open";

  useEffect(() => {
    if (!visible || identity === null) return;
    function reportForeground(foreground: boolean) {
      void setForegroundPullRequestTicket(reference, foreground).catch(
        () => {},
      );
    }
    function onFocus() {
      reportForeground(true);
      setRequest((current) => ({
        ...current,
        generation: current.generation + 1,
        reason: "open",
      }));
    }
    function onBlur() {
      reportForeground(false);
    }
    function onSourceControlReturn() {
      setRequest((current) => ({
        ...current,
        generation: current.generation + 1,
        reason: "recovery",
      }));
    }
    reportForeground(document.hasFocus());
    window.addEventListener("focus", onFocus);
    window.addEventListener("blur", onBlur);
    window.addEventListener(
      "ticketd:recheck-pull-requests",
      onSourceControlReturn,
    );
    return () => {
      reportForeground(false);
      window.removeEventListener("focus", onFocus);
      window.removeEventListener("blur", onBlur);
      window.removeEventListener(
        "ticketd:recheck-pull-requests",
        onSourceControlReturn,
      );
    };
  }, [identity, reference, visible]);

  useEffect(() => {
    if (!visible || activeKey === null || identity === null) return;
    const key = activeKey;
    const scope = identity;
    let canceled = false;
    let stop: (() => void) | undefined;
    let cacheReads = 0;
    let checking = true;
    let duringCheck: Watches | "pending" | "failed" | undefined;
    let refreshed: Watches | undefined;
    let retryTimer: number | undefined;
    const checkedRetryDeadlines = new Set<number>();

    function scheduleRetryRead(watches: Watches, now: number) {
      window.clearTimeout(retryTimer);
      let retryAt = Infinity;
      for (const watch of watches.values()) {
        const deadline = retryDeadline(watch);
        if (deadline < retryAt && !checkedRetryDeadlines.has(deadline)) {
          retryAt = deadline;
        }
      }
      if (!Number.isFinite(retryAt)) return;
      // A short transport pause can begin and end between scheduler ticks.
      // Wait through this millisecond because the bridge can send finer timestamps.
      const wait = Math.min(Math.max(0, retryAt + 1 - now), MAX_TIMEOUT_DELAY);
      retryTimer = window.setTimeout(() => {
        const currentTime = Date.now();
        if (currentTime <= retryAt) {
          scheduleRetryRead(watches, currentTime);
          return;
        }
        checkedRetryDeadlines.add(retryAt);
        void readCache(true);
      }, wait);
    }

    function report(
      watches: Watches,
      phase: "refreshing" | "ready" | "failed",
    ) {
      if (canceled) return;
      const now = Date.now();
      setResult({ key, identity: scope, phase, now, watches });
      scheduleRetryRead(watches, now);
    }
    function reportCheck(refreshed: Watches) {
      if (duringCheck === "pending") {
        // A cache read is verifying access after this refresh began.
        report(empty, "refreshing");
      } else if (duringCheck === undefined) {
        report(refreshed, "ready");
      } else if (duringCheck === "failed") {
        // A failed revalidation cannot authorize the overlapping refresh.
        report(empty, "failed");
        void readCache();
      } else {
        const { watches, recheck } = mergeConcurrentWatches(
          duringCheck,
          refreshed,
        );
        report(watches, "ready");
        if (recheck) void readCache();
      }
    }
    async function readCache(revalidate = false) {
      if (canceled) return;
      const sequence = ++cacheReads;
      const concurrent = revalidate && (checking || duringCheck === "pending");
      if (concurrent) duringCheck = "pending";
      try {
        const watches = indexWatches(
          await readTicketPullRequests(reference, "cached"),
        );
        if (canceled || sequence !== cacheReads) return;
        if (concurrent) {
          duringCheck = watches;
          if (refreshed) {
            reportCheck(refreshed);
            return;
          }
        }
        report(watches, checking ? "refreshing" : "ready");
      } catch {
        if (canceled || sequence !== cacheReads) return;
        if (concurrent) duringCheck = "failed";
        report(empty, "failed");
        if (concurrent && refreshed) void readCache();
      }
    }
    async function check() {
      // Verify the selected local credential before showing its cached details.
      await readCache();
      if (canceled) return;
      try {
        refreshed = indexWatches(
          await readTicketPullRequests(
            reference,
            force ? "refresh" : "if_stale",
          ),
        );
        if (canceled) return;
        checking = false;
        reportCheck(refreshed);
      } catch {
        cacheReads += 1;
        checking = false;
        duringCheck = undefined;
        report(empty, "failed");
      }
    }
    void listenForPullRequestObservations(() => void readCache(true))
      .then((unlisten) => {
        if (canceled) unlisten();
        else stop = unlisten;
      })
      .catch(() => {});
    void check();
    return () => {
      canceled = true;
      window.clearTimeout(retryTimer);
      stop?.();
    };
  }, [activeKey, force, identity, reference, visible]);

  const current = visible && result?.key === activeKey ? result : null;
  // Preserve the visible result as a manual refresh begins. Returning from
  // another view or rechecking the account starts from the authored evidence.
  const retained =
    visible && request.reason === "refresh" && result?.identity === identity
      ? result.watches
      : empty;
  const watches = current?.watches ?? retained;
  const now = result?.now ?? 0;
  let nextExpiry = Infinity;
  for (const watch of watches.values()) {
    if (!watch.fresh_until || watch.problem) continue;
    const deadline = Date.parse(watch.fresh_until);
    if (deadline > now) nextExpiry = Math.min(nextExpiry, deadline);
  }
  useEffect(() => {
    if (!Number.isFinite(nextExpiry)) return;
    const scheduledAt = Date.now();
    const wait = Math.min(
      Math.max(0, nextExpiry - scheduledAt),
      MAX_TIMEOUT_DELAY,
    );
    const timer = window.setTimeout(() => {
      setResult((latest) =>
        latest === result && latest
          ? { ...latest, now: Math.max(Date.now(), scheduledAt + wait) }
          : latest,
      );
    }, wait);
    return () => window.clearTimeout(timer);
  }, [nextExpiry, result]);

  return {
    watches,
    now,
    checking: current === null || current.phase === "refreshing",
    failed: current?.phase === "failed",
    refresh: () =>
      setRequest((current) => ({
        ...current,
        generation: current.generation + 1,
        reason: "refresh",
      })),
  };
}
