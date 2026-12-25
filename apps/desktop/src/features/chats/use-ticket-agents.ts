import { use, useEffect, useEffectEvent, useMemo, useState } from "react";
import { useChatClient } from "@/features/chats/client";
import { keepUnchanged } from "@/features/chats/model";
import {
  ChatFeatureContext,
  TicketAgentDigestContext,
  useChatFeature,
} from "@/features/chats/use-chats";
import type { TicketAgent } from "@/features/chats/ticket-agents";

/** One host projection for the ticket-scanning views. Null until the host supplies one. */
export function useTicketAgentDigest(): ReadonlyMap<
  string,
  TicketAgent[]
> | null {
  const shared = use(TicketAgentDigestContext);
  // Reads the whole Chat context only where nothing gives the digest alone.
  const agents =
    shared === undefined
      ? use(ChatFeatureContext).overview.ticket_agents
      : shared;
  return useMemo(() => (agents ? new Map(agents) : null), [agents]);
}

/**
 * The agents at work on one ticket, kept current: refetched whenever the host
 * says anything changed. Null until the first answer for this ticket. A host
 * that cannot say (an older one, or a failed read) is no list: the ticket's
 * line then works from its linked Chats alone, as it did before.
 */
export function useTicketAgents(ticketId: string | null): TicketAgent[] | null {
  const client = useChatClient();
  const { revision } = useChatFeature();
  const [state, setState] = useState<{
    ticketId: string;
    agents: TicketAgent[];
  } | null>(null);
  const read = useEffectEvent((id: string) => client.ticketAgents(id));
  useEffect(() => {
    if (!ticketId) return;
    let current = true;
    read(ticketId).then(
      (agents) =>
        current &&
        setState((last) => keepUnchanged(last, { ticketId, agents })),
      () => current && setState({ ticketId, agents: [] }),
    );
    return () => {
      current = false;
    };
  }, [client, ticketId, revision]);
  if (!ticketId) return [];
  return state?.ticketId === ticketId ? state.agents : null;
}
