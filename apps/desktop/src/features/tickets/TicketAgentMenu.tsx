import type { ReactElement, ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Tooltip } from "@/components/ui/tooltip";
import { HarnessMark } from "@/features/chats/HarnessMark";
import {
  agentName,
  agentTask,
  type TicketAgent,
  type TicketAgentRequest,
} from "@/features/chats/ticket-agents";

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

export function TicketAgentMenu({
  details,
  trigger,
  requests,
  others,
  onOpen,
}: {
  details: ReactNode;
  trigger: ReactElement;
  requests: readonly TicketAgentRequest[];
  others: readonly TicketAgent[];
  onOpen: (agent: TicketAgent, id?: string) => void;
}) {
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
              onSelect={() => onOpen(request.agent, request.id)}
            />
          ))}
          {requests.length > 0 && others.length > 0 && (
            <DropdownMenuSeparator />
          )}
          {others.map((agent) => (
            <TicketAgentChoice
              key={agent.id}
              agent={agent}
              onSelect={() => onOpen(agent)}
            />
          ))}
        </DropdownMenuGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
