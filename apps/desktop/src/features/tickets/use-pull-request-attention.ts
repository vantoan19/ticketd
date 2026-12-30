import {
  useCallback,
  useEffect,
  useMemo,
  useState,
  useSyncExternalStore,
} from "react";
import type { Ticket } from "@/lib/api/client";
import { listenForPullRequestObservations } from "@/lib/api/github-pull-requests";
import { readTicketPullRequestAttention } from "@/lib/api/github-pull-request-attention";
import { read, skip, useRead, useVisible } from "@/lib/workspace-reads";

export type PullRequestAttention = {
  kind: "checks_failed" | "changes_requested";
  label: "Checks failed" | "Changes requested";
  description: string;
};

const empty: ReadonlyMap<string, PullRequestAttention> = new Map();

let accountCheckEpoch = 0;
type EpochSubscriber = { notify: () => void; active: boolean };
const epochSubscribers = new Set<EpochSubscriber>();

function handleAccountRecheck() {
  accountCheckEpoch += 1;
  for (const subscriber of epochSubscribers) {
    if (subscriber.active) subscriber.notify();
  }
}

function handleVisibilityChange() {
  if (document.visibilityState === "visible") {
    handleAccountRecheck();
  }
}

function addAccountRecheckListener(subscriber: EpochSubscriber): () => void {
  if (epochSubscribers.size === 0 && typeof window !== "undefined") {
    window.addEventListener("focus", handleAccountRecheck);
    window.addEventListener(
      "ticketd:recheck-pull-requests",
      handleAccountRecheck,
    );
    document.addEventListener("visibilitychange", handleVisibilityChange);
  }
  epochSubscribers.add(subscriber);
  return () => {
    epochSubscribers.delete(subscriber);
    if (epochSubscribers.size === 0 && typeof window !== "undefined") {
      window.removeEventListener("focus", handleAccountRecheck);
      window.removeEventListener(
        "ticketd:recheck-pull-requests",
        handleAccountRecheck,
      );
      document.removeEventListener("visibilitychange", handleVisibilityChange);
    }
  };
}

function readAccountCheckEpoch() {
  return accountCheckEpoch;
}

/** `check` is the account check it was read after: an earlier one's flags are not reused. */
const attentionRead = read({
  key: "ticket-pull-request-attention",
  // A read that fails says nothing about access to the pull requests: no flags.
  call: ({ scope }: { scope: string; check: number }) =>
    readTicketPullRequestAttention(JSON.parse(scope) as string[]).catch(
      () => [],
    ),
  failure: "check linked pull requests",
});

function reason(label: string, count: number) {
  return `${label} on ${count} pull request${count === 1 ? "" : "s"}.`;
}

export function usePullRequestAttention(
  tickets: readonly Pick<Ticket, "reference" | "trashed">[],
) {
  const visible = useVisible();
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
  const subscribeEpoch = useCallback(
    (notify: () => void) => addAccountRecheckListener({ notify, active }),
    [active],
  );
  const accountVersion = useSyncExternalStore(
    subscribeEpoch,
    readAccountCheckEpoch,
    readAccountCheckEpoch,
  );
  const { value: rows, retry } = useRead(
    attentionRead,
    active ? { scope, check: accountVersion } : skip,
    { discardWhenUnused: true },
  );
  // An answer holds only what is still current, so this moves at an expiry alone.
  const [now, setNow] = useState(() => Date.now());

  useEffect(() => {
    if (!active) return;
    let stopped = false;
    let unlisten: (() => void) | undefined;
    void listenForPullRequestObservations(() => {
      if (!stopped) void retry();
    })
      .then((unsubscribe) => {
        if (stopped) unsubscribe();
        else unlisten = unsubscribe;
      })
      .catch(() => {});
    return () => {
      stopped = true;
      unlisten?.();
    };
  }, [active, retry]);

  const { byTicket, nextExpiry } = useMemo(() => {
    if (!rows?.length) return { byTicket: empty, nextExpiry: Infinity };
    const byTicket = new Map<string, PullRequestAttention>();
    let nextExpiry = Infinity;
    const stillCurrent = (deadline: number) => deadline > now;
    for (const row of rows) {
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
  }, [rows, now]);

  useEffect(() => {
    if (!Number.isFinite(nextExpiry)) return;
    const started = Date.now();
    const wait = Math.min(Math.max(0, nextExpiry - started), 2_147_483_647);
    const timer = window.setTimeout(
      () => setNow(Math.max(Date.now(), started + wait)),
      wait,
    );
    return () => window.clearTimeout(timer);
  }, [now, nextExpiry]);

  return byTicket;
}
