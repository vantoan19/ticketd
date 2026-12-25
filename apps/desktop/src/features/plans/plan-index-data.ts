import {
  liveTicketAgents,
  type TicketAgent,
} from "@/features/chats/ticket-agents";
import { useTicketAgentDigest } from "@/features/chats/use-ticket-agents";
import { client, type FindFilter } from "@/lib/api/client";
import {
  plansClient,
  type PlanCounts,
  type PlanWorkSummary,
} from "@/lib/api/plans";
import { read, skip, useRead } from "@/lib/workspace-reads";

export type PlanIndexData = {
  counts: PlanCounts | undefined;
  details: PlanWorkSummary | null;
  /** The Plan's Documents out of the Trash. */
  documents?: number;
};

const planIndexRead = read({
  key: "plan-index-row",
  async call(id: string): Promise<PlanIndexData> {
    const view = await plansClient.index(id);
    return {
      counts: view.counts,
      details: view.work_summary,
      documents: view.documents.filter((item) => !item.trashed).length,
    };
  },
  failure: "load Plan details",
});

export function usePlanIndexData(id: string) {
  return useRead(planIndexRead, id);
}

const EVERY_TICKET: FindFilter = {
  query: "",
  project: null,
  unlinked: false,
  plan: null,
  status: null,
  tags: [],
  availability: null,
  family: null,
  limit: 100,
  offset: 0,
};

/** Which Plan holds each ticket an agent is at work on. */
const agentTicketsRead = read({
  key: "plan-index-agent-tickets",
  async call(ids: string) {
    const { items } = await client.findTicketMetadata(
      EVERY_TICKET,
      ids.split(" "),
    );
    return items.map(({ id, plan_id }) => ({ id, plan_id }));
  },
  failure: "load the agents working in Plans",
});

/** The agents at work in each Plan, each counted once. */
export function usePlanAgents() {
  const digest = useTicketAgentDigest();
  const working = [...(digest ?? [])]
    .flatMap(([id, agents]) => (liveTicketAgents(agents).length ? [id] : []))
    .sort()
    .slice(0, EVERY_TICKET.limit);
  const { value } = useRead(
    agentTicketsRead,
    working.length ? working.join(" ") : skip,
  );
  const plans = new Map<string, Map<string, TicketAgent>>();
  for (const ticket of value ?? []) {
    if (!ticket.plan_id) continue;
    const agents = plans.get(ticket.plan_id) ?? new Map();
    for (const agent of liveTicketAgents(digest?.get(ticket.id)))
      agents.set(agent.id, agent);
    plans.set(ticket.plan_id, agents);
  }
  return new Map(
    [...plans].map(([plan, agents]) => [plan, [...agents.values()]]),
  );
}
