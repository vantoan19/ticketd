import { Fragment, memo, useContext, useId, useState } from "react";
import { Bot, ChevronRight } from "@/lib/icons";
import { Spinner } from "@/components/ui/spinner";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { Reference } from "@/components/ui/reference";
import { Tooltip } from "@/components/ui/tooltip";
import type {
  ItemOf,
  SubAgent,
  SubAgentLinkedTicket,
} from "@/features/chats/client";
import {
  goneWords,
  subAgentLabel,
  subAgentSuffix,
} from "@/features/chats/model";
import { StatusDot } from "@/components/ui/status-dot";
import { SubAgentsContext } from "@/features/chats/sub-agent-context";
import { useNow } from "@/features/chats/use-now";
import { TicketNavigation } from "@/features/tickets/navigation";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { plural } from "@/lib/format";

const STOPPERS = {
  person: "Stopped by you",
  ticketd: "Stopped by ticketd",
  main_agent: "Stopped by the main agent",
} as const;

/** Additional context for the row, when the harness reported it. */
function tooltipOf(row: ItemOf<"sub_agent">, record: SubAgent | undefined) {
  const parts = [
    "Sub-agent",
    record?.type,
    row.status === "stopped" && row.stopped_by && STOPPERS[row.stopped_by],
  ].filter(Boolean);
  return parts.length > 1 ? parts.join(" · ") : undefined;
}

function ticketAnchorLabel(ticket: SubAgentLinkedTicket) {
  return `Open ${ticket.reference} ${ticket.title}, ${ticket.status}${ticket.trashed ? goneWords("trashed") : ""}`;
}

/**
 * Up to 2 quiet sibling Ticket anchors (`StatusIcon` + `Reference`), plus a `+N`
 * overflow popover listing any remaining linked Tickets. Shared by `SubAgentRow`
 * and `SubAgentStrip`.
 */
export function SubAgentTicketAnchors({
  tickets,
  agentTitle,
  onNavigate,
}: {
  tickets: readonly SubAgentLinkedTicket[];
  agentTitle: string;
  onNavigate?: () => void;
}) {
  const openTicket = useContext(TicketNavigation);
  const [overflowOpen, setOverflowOpen] = useState(false);
  if (tickets.length === 0) return null;
  const inline = tickets.slice(0, 2);
  const overflow = tickets.slice(2);
  const open = (ticket: SubAgentLinkedTicket) => {
    setOverflowOpen(false);
    openTicket?.(ticket.reference);
    onNavigate?.();
  };
  return (
    <div
      className="chat-subagent-refs"
      role="group"
      aria-label={`Linked tickets for ${agentTitle}`}
    >
      {inline.map((ticket, index) => (
        <Fragment key={ticket.id}>
          {index > 0 && (
            <span className="chat-subagent-ref-sep" aria-hidden="true">
              ·
            </span>
          )}
          <button
            type="button"
            className="chat-quiet-ref"
            data-trashed={ticket.trashed ? "" : undefined}
            aria-label={ticketAnchorLabel(ticket)}
            onClick={() => open(ticket)}
          >
            <StatusIcon status={ticket.status} size={12} decorative />
            <Reference>{ticket.reference}</Reference>
          </button>
        </Fragment>
      ))}
      {overflow.length > 0 && (
        <Popover open={overflowOpen} onOpenChange={setOverflowOpen}>
          <PopoverTrigger asChild>
            <button
              type="button"
              className="chat-quiet-ref chat-quiet-ref-more"
              aria-label={`Show ${overflow.length} more linked ${overflow.length === 1 ? "ticket" : "tickets"}`}
            >
              +{overflow.length}
            </button>
          </PopoverTrigger>
          <PopoverContent
            align="end"
            variant="compact-list"
            aria-label="More linked tickets"
          >
            <div className="chat-subagent-overflow">
              <div className="chat-subagent-overflow-head">
                Linked tickets ({tickets.length})
              </div>
              {overflow.map((ticket) => (
                <button
                  key={ticket.id}
                  type="button"
                  className="chat-subagent-overflow-row"
                  data-trashed={ticket.trashed ? "" : undefined}
                  aria-label={ticketAnchorLabel(ticket)}
                  onClick={() => open(ticket)}
                >
                  <StatusIcon status={ticket.status} size={12} decorative />
                  <Reference>{ticket.reference}</Reference>
                  <span className="chat-subagent-overflow-title">
                    {ticket.title}
                  </span>
                  {ticket.trashed && (
                    <span className="chat-subagent-trashed-tag">
                      {goneWords("trashed").trim()}
                    </span>
                  )}
                </button>
              ))}
            </div>
          </PopoverContent>
        </Popover>
      )}
    </div>
  );
}

/**
 * One run of a sub-agent. Its current step or work totals sit under its title
 * and outcome, paired with sibling right-aligned Ticket anchors when Tickets are
 * linked. The primary button opens the sub-agent's view; Ticket anchors open
 * their Ticket directly.
 */
export const SubAgentRow = memo(function SubAgentRow({
  item,
  onOpen,
}: {
  item: ItemOf<"sub_agent">;
  onOpen:
    ((item: ItemOf<"sub_agent">, origin: HTMLElement) => void) | undefined;
}) {
  const branch = useContext(SubAgentsContext)(item.sub_agent);
  const record = branch?.agent;
  const detailId = useId();
  // A running sub-agent spins whether or not its parent turn has ended.
  const running = item.status === "running";
  const now = useNow(running);
  const title = record?.title ?? "Sub-agent";
  const suffix = subAgentSuffix(item, record, now);
  const linkedTickets = record?.linked_tickets ?? [];
  const model = record?.capabilities.model ? record.model : undefined;
  const nested = branch?.descendantCount ?? 0;
  const latest = record?.runs === item.run;
  const steps = record?.steps_count;
  const files = record?.files_changed ?? 0;
  const detail =
    !record || !latest
      ? undefined
      : running
        ? record.current_step
        : steps === undefined
          ? "\u00a0" // Not counted yet: the line keeps its place.
          : [
              steps > 0 && plural(steps, "step"),
              files > 0 && `${plural(files, "file")} changed`,
              record.runs > 1 &&
                (steps > 0 || files > 0) &&
                `across ${plural(record.runs, "run")}`,
            ]
              .filter(Boolean)
              .join(" · ");
  const description = [
    model && `${detailId}-model`,
    nested > 0 && `${detailId}-nested`,
    detail && detailId,
  ]
    .filter(Boolean)
    .join(" ");
  return (
    <div
      className="chat-subagent-row"
      data-anchor={`sub-agent:${item.id}`}
      data-state={item.status}
      data-running={running ? "" : undefined}
    >
      <Tooltip content={tooltipOf(item, record)} side="right">
        <button
          type="button"
          className="chat-steps chat-subagent"
          data-sub-agent={item.id}
          data-state={item.status}
          data-running={running ? "" : undefined}
          aria-label={subAgentLabel(title, item, record, now)}
          aria-describedby={description || undefined}
          onClick={(event) => onOpen?.(item, event.currentTarget)}
        >
          <span className="chat-row-icon" aria-hidden="true">
            <Bot size={16} />
          </span>
          <span className="chat-subagent-lines">
            <span className="chat-step-words" data-line="">
              <span className="chat-subagent-title">{title}</span>
              {model && (
                <span id={`${detailId}-model`} className="chat-subagent-model">
                  <span aria-hidden>· </span>
                  {model}
                </span>
              )}
              <span className="chat-step-suffix">
                {nested > 0 && (
                  <>
                    <span aria-hidden> · </span>
                    <span id={`${detailId}-nested`}>{nested} nested</span>
                  </>
                )}
                {suffix.map((part) => (
                  <Fragment key={part.text}>
                    <span aria-hidden> · </span>
                    <span data-outcome={part.outcome ? "" : undefined}>
                      {part.text}
                    </span>
                  </Fragment>
                ))}
              </span>
            </span>
            {detail && (
              <span id={detailId} className="chat-subagent-detail">
                {detail}
              </span>
            )}
          </span>
          {running && (
            <span className="chat-row-icon" aria-hidden="true">
              {branch?.approval || branch?.question ? (
                <StatusDot tone="attention" size={6} />
              ) : (
                <Spinner size={12} />
              )}
            </span>
          )}
          <ChevronRight size={14} className="chat-chevron" aria-hidden />
        </button>
      </Tooltip>
      <SubAgentTicketAnchors tickets={linkedTickets} agentTitle={title} />
    </div>
  );
});
