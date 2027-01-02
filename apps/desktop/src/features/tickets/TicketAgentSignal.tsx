import type { ReactElement, ReactNode } from "react";
import { lazyView } from "@/app/lazy-view";
import { Spinner } from "@/components/ui/spinner";
import { StatusDot } from "@/components/ui/status-dot";
import { Tooltip } from "@/components/ui/tooltip";
import { RecordAgentFace } from "@/features/agents/RecordAgentFace";
import { HarnessMark } from "@/features/chats/HarnessMark";
import {
  requestLabel,
  ticketAgentDetails,
  ticketAgentRequests,
  type TicketAgent,
  type TicketAgentRequest,
} from "@/features/chats/ticket-agents";
import { useChatRequests } from "@/features/chats/chat-contexts";
import { agentTarget, openAgentChat } from "./ticket-agent-state";
import "./ticket-agent-signal.css";

function TicketAgentMenuFallback({
  details,
  trigger,
}: {
  details: ReactNode;
  trigger: ReactElement;
  requests: readonly TicketAgentRequest[];
  others: readonly TicketAgent[];
  onOpen: (agent: TicketAgent, id?: string) => void;
}) {
  return <Tooltip content={details}>{trigger}</Tooltip>;
}

const LazyTicketAgentMenu = lazyView(
  () => import("./TicketAgentMenu").then((module) => module.TicketAgentMenu),
  TicketAgentMenuFallback,
);

export function TicketAgentSignal({
  agents,
  requests,
  working = "Working",
}: {
  agents: readonly TicketAgent[];
  requests: readonly TicketAgentRequest[];
  /** What the label says while nothing waits, such as a Plan's "7 working". */
  working?: string;
}) {
  const first = requests[0];
  return (
    <span className="ticket-agent-signal" data-waiting={!!first || undefined}>
      <span className="ticket-agent-marks" aria-hidden>
        {agents.map((agent) =>
          agent.started_agent_id ? (
            <RecordAgentFace key={agent.id} id={agent.started_agent_id} />
          ) : (
            <HarnessMark
              key={agent.id}
              harness={agent.harness_id}
              name={agent.harness_name}
              decorative
            />
          ),
        )}
      </span>
      {first ? (
        <StatusDot tone="attention" size={6} />
      ) : (
        <Spinner size={12} aria-hidden />
      )}
      <span className="ticket-agent-signal-label">
        {requests.length > 1
          ? `${requests.length} requests`
          : first
            ? requestLabel(first.kind)
            : working}
      </span>
    </span>
  );
}

export function TicketAgentPicker({
  agents,
  reference,
  keyboard,
  warning,
}: {
  agents: readonly TicketAgent[];
  reference: string;
  keyboard: boolean;
  warning?: string | null;
}) {
  const { requestChat } = useChatRequests();
  const requests = ticketAgentRequests(agents);
  const others = agents.filter((agent) => !agent.approval && !agent.question);
  const first = requests[0];
  const only = agents[0];
  const label = first ? requestLabel(first.kind) : "Working";
  const accessibleLabel = first
    ? `${label} for ${reference}`
    : `${label} on ${reference}`;
  const open = (agent: TicketAgent, id?: string) =>
    requestChat(openAgentChat(agentTarget(agent, id), reference, true));
  const trigger = (
    <button
      type="button"
      className="ticket-agent-picker"
      tabIndex={keyboard ? 0 : -1}
      aria-label={accessibleLabel}
      onClick={
        only && requests.length + others.length === 1
          ? () => open(only, first?.id)
          : undefined
      }
    >
      <TicketAgentSignal agents={agents} requests={requests} />
    </button>
  );
  const details = (
    <span className="whitespace-pre-line">
      {[ticketAgentDetails(agents, requests), warning]
        .filter(Boolean)
        .join("\n")}
    </span>
  );
  if (requests.length + others.length === 1) {
    return <Tooltip content={details}>{trigger}</Tooltip>;
  }
  return (
    <LazyTicketAgentMenu
      details={details}
      trigger={trigger}
      requests={requests}
      others={others}
      onOpen={open}
    />
  );
}
