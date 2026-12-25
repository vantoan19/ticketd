import { createContext, use } from "react";
import type { LatestUpdate } from "@/lib/api/progress";
import { showsTrackedWork, type TicketAgentState } from "./ticket-agent-state";

type Agent = {
  reference: string | undefined;
  openedWithCard: boolean | null;
  ready: boolean;
  state: TicketAgentState | null;
  reportUnknownAnswer: () => void;
  dismissWork?: (id: string) => Promise<boolean>;
  dismissedWork?: boolean;
  update: LatestUpdate | null;
};

export const AgentContext = createContext<Agent | null>(null);

/** The ticket whose card shows an agent's request, if one does. */
export const requestedTicket = (
  agent: Pick<Agent, "reference" | "ready" | "openedWithCard" | "state"> | null,
) =>
  agent?.state?.kind === "request" &&
  (agent.openedWithCard || (agent.ready && showsTrackedWork(agent.state)))
    ? agent.reference
    : undefined;

/** Apart from the agent, so that a ticket's page is not drawn again with every step it takes. */
export const RequestedTicketContext = createContext<string | null | undefined>(
  null,
);
/** Reads the whole agent only where nothing gives the request alone. */
export function useRequestedTicket() {
  const requested = use(RequestedTicketContext);
  return requested === null ? requestedTicket(use(AgentContext)) : requested;
}
