import { recordOriginSchema } from "@/lib/api/provenance";
import { g, type Infer, type Input } from "@/lib/wire-guard";
import { retentionSchema } from "@/features/chats/client-core";
import type { ChatSummary } from "@/features/chats/client";

/**
 * The agents at work on one ticket (T-UB271 reads it, T-UB238 supplies it).
 * Nothing here is a harness wire format: the host decides who counts, and the
 * ticket's label only words and opens what it is told.
 *
 * Who counts: the main agent of a Chat linked to the ticket while its turn runs,
 * and any agent (main or sub-agent) with a credited write on the ticket while it
 * runs. The list is sent in display order: an agent waiting for approval first,
 * then Chat by Chat (the most recently active first), each Chat's main agent
 * before its sub-agents, oldest start first. The ticket never reorders it.
 */
export const ticketAgentSchema = g.object({
  /** Unique in the list: the Chat's id, or "{chat id}:{sub-agent id}". Names the row for keys and focus. */
  id: g.string(),
  chat_id: g.string(),
  /** The Agent this Chat was started for on this ticket, on its main agent's row. */
  started_agent_id: g.string().nullish(),
  /** The Agent a handed over Chat belongs to, while they are the one at work. */
  agent_id: g.string().nullish(),
  agent_name: g.string().nullish(),
  /** They are on another Harness than their profile names, in this Chat only. */
  for_this_chat_only: g.boolean().optional(),
  /** Which Chat list the Chat is in; opening it selects that list. */
  retention: retentionSchema.default("active"),
  chat_title: g.string(),
  /** The SubAgent.id in that Chat. Absent: the main agent. */
  sub_agent: g.string().nullish(),
  harness_id: g.string().nullish(),
  harness_name: g.string(),
  /** The model as the harness's display name ("Claude Sonnet 5.5"). Absent: the harness name is the agent's name. */
  model: g.string().nullish(),
  /** The sub-agent's title, or the Chat's title for the main agent. */
  title: g.string(),
  /** When the work the clock counts began: the turn's start (main agent) or the run's start (sub-agent). */
  started_at: g.string(),
  /** A main agent's current step in words ("Waiting for 2 sub-agents", "Running npm test"). Not read for a sub-agent: its title is its line. */
  doing: g.string().nullish(),
  /** A request waiting for the person: `summary` is the command (or subject) it asks to run. */
  approval: g
    .object({ id: g.string().optional(), summary: g.string() })
    .nullish(),
  question: g.object({ id: g.string(), summary: g.string() }).nullish(),
  request_after_finish: g.boolean().optional(),
  work: g
    .object({
      id: g.string(),
      task: g.string(),
      state: g.enum(["working", "interrupted"]),
      unidentified_sub_agent: g.boolean(),
      origin: recordOriginSchema.nullish(),
    })
    .nullish(),
});
export type TicketAgent = Infer<typeof ticketAgentSchema>;
/** What a host may send: the defaults are filled in on parsing. */
export type TicketAgentInput = Input<typeof ticketAgentSchema>;
export const ticketAgentsSchema = g.array(ticketAgentSchema);

/** A saved Agent's name, with the model and Harness as fallbacks. */
export const agentName = (
  agent: Pick<TicketAgent, "agent_name" | "model" | "harness_name" | "work"> & {
    started_agent_name?: ChatSummary["started_agent_name"];
    sub_agent?: TicketAgent["sub_agent"] | ChatSummary["sub_agent"];
  },
) => {
  // An interrupted main attempt retains its Turn's Harness. The Agent and
  // model fields refer to the live session, which may have changed since then.
  if (
    agent.work?.unidentified_sub_agent ||
    (agent.work?.state === "interrupted" && !agent.sub_agent)
  ) {
    return agent.harness_name;
  }

  return (
    agent.agent_name ??
    agent.started_agent_name ??
    (agent.model?.trim() || agent.harness_name)
  );
};

const EMPTY_LIVE_AGENTS: TicketAgent[] = [];
export const EMPTY_AGENTS: readonly TicketAgent[] = EMPTY_LIVE_AGENTS;

export function liveTicketAgents(
  agents: readonly TicketAgent[] = EMPTY_AGENTS,
): TicketAgent[] {
  if (agents.length === 0) return EMPTY_LIVE_AGENTS;
  const live = agents.filter((agent) => agent.work?.state !== "interrupted");
  return live.length === 0 ? EMPTY_LIVE_AGENTS : live;
}

export type TicketAgentRequest = {
  agent: TicketAgent;
  kind: "approval" | "question";
  id: string | undefined;
  summary: string;
};

export function ticketAgentRequests(
  agents: readonly TicketAgent[],
): TicketAgentRequest[] {
  const approvals: TicketAgentRequest[] = [];
  const questions: TicketAgentRequest[] = [];
  for (const agent of agents) {
    if (agent.approval)
      approvals.push({
        agent,
        kind: "approval",
        id: agent.approval.id,
        summary: agent.approval.summary,
      });
    if (agent.question)
      questions.push({ agent, kind: "question", ...agent.question });
  }
  return [...approvals, ...questions];
}

export const agentTask = (agent: TicketAgent) =>
  agent.work?.task ?? agent.doing ?? agent.title;

export const requestLabel = (kind: TicketAgentRequest["kind"]) =>
  kind === "approval" ? "Approval needed" : "Needs reply";

export function ticketAgentDetails(
  agents: readonly TicketAgent[],
  requests: readonly TicketAgentRequest[],
) {
  return [
    ...requests.map(
      ({ agent, kind, summary }) =>
        `${agentName(agent)} · ${requestLabel(kind)} · ${summary}`,
    ),
    ...agents.map(
      (agent) =>
        `${agentName(agent)} · ${agentTask(agent)}${agent.work?.unidentified_sub_agent ? " · Sub-agent unidentified" : ""}`,
    ),
  ].join("\n");
}
