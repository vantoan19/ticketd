import { useMemo } from "react";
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

const EMPTY_PLAN_AGENTS: ReadonlyMap<string, TicketAgent[]> = new Map();

/** The agents at work in each Plan, each counted once. */
export function usePlanAgents() {
  const digest = useTicketAgentDigest();
  const workingKey = useMemo(() => {
    if (!digest || digest.size === 0) return "";
    const working: string[] = [];
    for (const [id, agents] of digest) {
      if (liveTicketAgents(agents).length > 0) working.push(id);
    }
    working.sort();
    return working.slice(0, EVERY_TICKET.limit).join(" ");
  }, [digest]);
  const { value } = useRead(agentTicketsRead, workingKey ? workingKey : skip);
  return useMemo(() => {
    if (!value?.length || !digest) return EMPTY_PLAN_AGENTS;
    const plans = new Map<string, Map<string, TicketAgent>>();
    for (const ticket of value) {
      if (!ticket.plan_id) continue;
      const live = liveTicketAgents(digest.get(ticket.id));
      if (live.length === 0) continue;
      let agents = plans.get(ticket.plan_id);
      if (!agents) {
        agents = new Map();
        plans.set(ticket.plan_id, agents);
      }
      for (const agent of live) agents.set(agent.id, agent);
    }
    if (plans.size === 0) return EMPTY_PLAN_AGENTS;
    const result = new Map<string, TicketAgent[]>();
    for (const [plan, agents] of plans) {
      result.set(plan, [...agents.values()]);
    }
    return result;
  }, [digest, value]);
}
