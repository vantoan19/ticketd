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
    function report(
      watches: GithubPullRequestWatch[],
      phase: "refreshing" | "ready" | "failed",
    ) {
      if (!canceled)
        setResult({
          key,
          identity: scope,
          phase,
          watches: new Map(
            watches.map((watch) => [pullRequestId(watch.key), watch]),
          ),
        });
    }
    async function check() {
      // The core first checks the current local credential. Only its cache can
      // appear while HTTPS is in flight, including after an external account switch.
      try {
        const cached = await readTicketPullRequests(reference, "cached");
        if (canceled) return;
        report(cached, "refreshing");
        const refreshed = await readTicketPullRequests(
          reference,
          force ? "refresh" : "if_stale",
        );
        report(refreshed, "ready");
      } catch {
        report([], "failed");
      }
    }
    void check();
    return () => {
      canceled = true;
    };
  }, [activeKey, force, identity, reference, visible]);

  useEffect(() => {
    if (!visible || activeKey === null) return;
    let canceled = false;
    let stop: (() => void) | undefined;
    let reads = 0;
    void listenForPullRequestObservations(() => {
      const sequence = ++reads;
      void readTicketPullRequests(reference, "cached")
        .then((watches) => {
          if (canceled || sequence !== reads) return;
          setResult((current) => {
            if (current?.key !== activeKey || current.phase === "refreshing")
              return current;
            return {
              ...current,
              phase: "ready",
              watches: new Map(
                watches.map((watch) => [pullRequestId(watch.key), watch]),
              ),
            };
          });
        })
        .catch(() => {});
    })
      .then((unlisten) => {
        if (canceled) unlisten();
        else stop = unlisten;
      })
      .catch(() => {});
    return () => {
      canceled = true;
      stop?.();
    };
  }, [activeKey, reference, visible]);

  const current = visible && result?.key === activeKey ? result : null;
  // Preserve the visible result as a manual refresh begins. Returning from
  // another view or rechecking the account starts from the authored evidence.
  const retained =
    visible && request.reason === "refresh" && result?.identity === identity
      ? result.watches
      : empty;
  return {
    watches: current?.watches ?? retained,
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
