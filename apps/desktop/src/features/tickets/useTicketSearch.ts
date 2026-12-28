import { useEffect, useEffectEvent, useState } from "react";
import { client, type Ticket } from "@/lib/api/client";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { typedReference } from "./ticket-references";

const MATCHES = 8;
const DELAY_MS = 150;

/**
 * Looks tickets up for a picker as the person types: the core's search plus an
 * exact reference such as T-KQ12, de-duplicated and trimmed to a short list.
 * `accept` says which tickets may be offered at all. Draft blockers also offer
 * blank-query suggestions and keep the full search page.
 */
export function useTicketSearch(
  query: string,
  open: boolean,
  accept: (ticket: Ticket) => boolean,
  { includeEmpty = false, limit = MATCHES } = {},
) {
  const text = query.trim();
  const enabled = open && (includeEmpty || text !== "");
  // Returning to the same text or retrying starts a fresh lookup.
  const [request, setRequest] = useState({ text, enabled, limit });
  if (
    request.text !== text ||
    request.enabled !== enabled ||
    request.limit !== limit
  )
    setRequest({ text, enabled, limit });
  const [answer, setAnswer] = useState<{
    request: typeof request;
    items: Ticket[];
    failure: FailureDescription | null;
  } | null>(null);
  const keep = useEffectEvent(accept);
  useEffect(() => {
    const { text, enabled, limit } = request;
    if (!enabled) return;
    let active = true;
    const timer = window.setTimeout(() => {
      const lookups: Promise<Ticket[]>[] = [
        client.searchTickets(text, "all", 0),
      ];
      // An exact reference is what was asked for, so it leads the list.
      if (typedReference.test(text))
        lookups.unshift(
          client.showTicket(text.toUpperCase()).then(
            (found) => [found],
            () => [],
          ),
        );
      void Promise.all(lookups).then(
        (lists) => {
          if (!active) return;
          const seen = new Set<string>();
          setAnswer({
            request,
            failure: null,
            items: lists
              .flat()
              .filter(
                (item) =>
                  keep(item) &&
                  !seen.has(item.reference) &&
                  seen.add(item.reference),
              )
              .slice(0, limit),
          });
        },
        (reason: unknown) => {
          if (active)
            setAnswer({
              request,
              items: [],
              failure: describeFailure(reason, "search tickets"),
            });
        },
      );
    }, DELAY_MS);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [request]);
  const current = answer?.request === request ? answer : null;
  const failure = current?.failure ?? null;
  return {
    pending: enabled && !current,
    results: current?.items ?? [],
    error: failure ? `${failure.title}. ${failure.sentence}` : "",
    failure,
    retry: () => setRequest((previous) => ({ ...previous })),
  };
}
