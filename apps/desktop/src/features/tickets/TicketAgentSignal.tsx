import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Spinner } from "@/components/ui/spinner";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { StatusDot } from "@/components/ui/status-dot";
import { Tooltip } from "@/components/ui/tooltip";
import { HarnessMark } from "@/features/chats/HarnessMark";
import {
  agentName,
  agentTask,
  requestLabel,
  ticketAgentDetails,
  ticketAgentRequests,
  type TicketAgent,
  type TicketAgentRequest,
} from "@/features/chats/ticket-agents";
import { useChatRequests } from "@/features/chats/chat-contexts";
import { agentTarget, openAgentChat } from "./ticket-agent-state";
import "./ticket-agent-signal.css";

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
        {agents.map((agent) => (
          <HarnessMark
            key={agent.id}
            harness={agent.harness_id}
            name={agent.harness_name}
            decorative
          />
        ))}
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

export function TicketAgentChoice({
  agent,
  request,
  onSelect,
}: {
  agent: TicketAgent;
  request?: TicketAgentRequest;
  onSelect: () => void;
}) {
  const worker =
    agent.sub_agent && !agent.work ? agent.title : agentName(agent);
  const asker = agent.sub_agent ? worker : agent.chat_title;
  const requestTitle =
    request && (request.kind === "approval" ? "Approval needed" : "Question");
  const task = agentTask(agent);
  const detail =
    request?.summary ?? (task === worker ? agent.chat_title : task);
  return (
    <DropdownMenuItem onSelect={onSelect}>
      <HarnessMark
        harness={agent.harness_id}
        name={agent.harness_name}
        decorative
      />
      <span className="ticket-agent-choice">
        <span>{requestTitle ? `${requestTitle} · ${asker}` : worker}</span>
        <span className="text-muted-foreground">
          {detail !== worker && detail}
          {agent.work?.unidentified_sub_agent &&
            ` · Sub-agent unidentified in ${agent.chat_title}`}
        </span>
      </span>
      <DesktopIcon name="ArrowUpRight" size="inherit" />
    </DropdownMenuItem>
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
    <DropdownMenu>
      <Tooltip content={details}>
        <DropdownMenuTrigger asChild>{trigger}</DropdownMenuTrigger>
      </Tooltip>
      <DropdownMenuContent
        align="start"
        className="w-70 max-w-(--radix-dropdown-menu-content-available-width)"
        aria-label="Agents on this ticket"
      >
        <DropdownMenuLabel>Agents on this ticket</DropdownMenuLabel>
        <DropdownMenuGroup>
          {requests.map((request) => (
            <TicketAgentChoice
              key={request.id ?? `${request.agent.id}:${request.kind}`}
              agent={request.agent}
              request={request}
              onSelect={() => open(request.agent, request.id)}
            />
          ))}
          {requests.length > 0 && others.length > 0 && (
            <DropdownMenuSeparator />
          )}
          {others.map((agent) => (
            <TicketAgentChoice
              key={agent.id}
              agent={agent}
              onSelect={() => open(agent)}
            />
          ))}
        </DropdownMenuGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
