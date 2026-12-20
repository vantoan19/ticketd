import { useEffect, useMemo, useState } from "react";
import type { Ticket } from "@/lib/api/client";
import { listenForPullRequestObservations } from "@/lib/api/github-pull-requests";
import { readTicketPullRequestAttention } from "@/lib/api/github-pull-request-attention";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { useVisible } from "@/lib/workspace-reads";

export type PullRequestAttention = {
  kind: "checks_failed" | "changes_requested";
  label: "Checks failed" | "Changes requested";
  description: string;
};

const empty: ReadonlyMap<string, PullRequestAttention> = new Map();
type Projection = Awaited<ReturnType<typeof readTicketPullRequestAttention>>;

function reason(label: string, count: number) {
  return `${label} on ${count} pull request${count === 1 ? "" : "s"}.`;
}

export function usePullRequestAttention(
  tickets: readonly Pick<Ticket, "reference" | "trashed">[],
) {
  const visible = useVisible();
  const workspaceVersion = useWorkspaceChange();
  const scope = useMemo(
    () =>
      JSON.stringify(
        [
          ...new Set(
            tickets
              .filter((ticket) => !ticket.trashed)
              .map((ticket) => ticket.reference),
          ),
        ].sort(),
      ),
    [tickets],
  );
  const active = visible && scope !== "[]";
  const [cacheVersion, setCacheVersion] = useState(0);
  const [accountCheck, setAccountCheck] = useState({ active, version: 0 });
  const accountVersion = accountCheck.version;
  // A hidden view cannot carry its previous account check into the next render.
  if (accountCheck.active !== active) {
    setAccountCheck({ active, version: accountVersion + 1 });
  }
  const [result, setResult] = useState<{
    scope: string;
    accountVersion: number;
    rows: Projection;
    now: number;
  }>();

  useEffect(() => {
    if (!active) return;
    let stopped = false;
    let unlisten: (() => void) | undefined;
    void listenForPullRequestObservations(() => {
      if (!stopped) setCacheVersion((current) => current + 1);
    })
      .then((unsubscribe) => {
        if (stopped) unsubscribe();
        else unlisten = unsubscribe;
      })
      .catch(() => {});
    const recheckAccount = () =>
      setAccountCheck((current) => ({
        ...current,
        version: current.version + 1,
      }));
    window.addEventListener("focus", recheckAccount);
    window.addEventListener("ticketd:recheck-pull-requests", recheckAccount);
    return () => {
      stopped = true;
      unlisten?.();
      window.removeEventListener("focus", recheckAccount);
      window.removeEventListener(
        "ticketd:recheck-pull-requests",
        recheckAccount,
      );
    };
  }, [active]);

  useEffect(() => {
    if (!active) return;
    let stopped = false;
    function report(rows: Projection) {
      if (!stopped) setResult({ scope, accountVersion, rows, now: Date.now() });
    }
    void readTicketPullRequestAttention(JSON.parse(scope) as string[])
      .then(report)
      .catch(() => report([]));
    return () => {
      stopped = true;
    };
  }, [active, scope, workspaceVersion, accountVersion, cacheVersion]);

  const current =
    active &&
    accountCheck.active === active &&
    result?.scope === scope &&
    result.accountVersion === accountVersion
      ? result
      : undefined;
  const { byTicket, nextExpiry } = useMemo(() => {
    if (!current) return { byTicket: empty, nextExpiry: Infinity };
    const byTicket = new Map<string, PullRequestAttention>();
    let nextExpiry = Infinity;
    const stillCurrent = (deadline: number) => deadline > current.now;
    for (const row of current.rows) {
      const failures = row.checks_failed_until.filter(stillCurrent);
      const requests = row.changes_requested_until.filter(stillCurrent);
      const failed = failures.length;
      const requested = requests.length;
      if (failed === 0 && requested === 0) continue;
      for (const deadline of failures)
        nextExpiry = Math.min(nextExpiry, deadline);
      for (const deadline of requests)
        nextExpiry = Math.min(nextExpiry, deadline);
      byTicket.set(row.reference, {
        kind: failed ? "checks_failed" : "changes_requested",
        label: failed ? "Checks failed" : "Changes requested",
        description: [
          failed ? reason("Checks failed", failed) : "",
          requested ? reason("Changes requested", requested) : "",
        ]
          .filter(Boolean)
          .join(" "),
      });
    }
    return { byTicket, nextExpiry };
  }, [current]);

  useEffect(() => {
    if (!current || !Number.isFinite(nextExpiry)) return;
    const now = Date.now();
    const wait = Math.min(Math.max(0, nextExpiry - now), 2_147_483_647);
    const timer = window.setTimeout(() => {
      setResult((latest) =>
        latest === current
          ? { ...latest, now: Math.max(Date.now(), now + wait) }
          : latest,
      );
    }, wait);
    return () => window.clearTimeout(timer);
  }, [current, nextExpiry]);

  return byTicket;
}
