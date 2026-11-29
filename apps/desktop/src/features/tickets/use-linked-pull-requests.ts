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

const empty = new Map<string, GithubPullRequestWatch>();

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
    watches: Map<string, GithubPullRequestWatch>;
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
    function report(
      watches: GithubPullRequestWatch[],
      phase: "refreshing" | "ready" | "failed",
    ) {
      if (!canceled)
        setResult({
          key,
          identity: scope,
          phase,
          now: Date.now(),
          watches: new Map(
            watches.map((watch) => [pullRequestId(watch.key), watch]),
          ),
        });
    }
    async function readCache() {
      const sequence = ++cacheReads;
      try {
        const watches = await readTicketPullRequests(reference, "cached");
        if (sequence === cacheReads)
          report(watches, checking ? "refreshing" : "ready");
      } catch {
        if (sequence === cacheReads) report([], "failed");
      }
    }
    async function check() {
      // Verify the selected local credential before showing its cached details.
      await readCache();
      if (canceled) return;
      try {
        const refreshed = await readTicketPullRequests(
          reference,
          force ? "refresh" : "if_stale",
        );
        cacheReads += 1;
        checking = false;
        report(refreshed, "ready");
      } catch {
        cacheReads += 1;
        checking = false;
        report([], "failed");
      }
    }
    void listenForPullRequestObservations(() => void readCache())
      .then((unlisten) => {
        if (canceled) unlisten();
        else stop = unlisten;
      })
      .catch(() => {});
    void check();
    return () => {
      canceled = true;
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
    const wait = Math.min(Math.max(0, nextExpiry - scheduledAt), 2_147_483_647);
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
