import { Fragment, memo, useContext, useId, useState } from "react";
import { statusWord } from "@/lib/statuses";
import { Bot, Check, X } from "@/lib/icons";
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
  subAgentClock,
  subAgentLabel,
  subAgentSecondLine,
  subAgentSuffix,
} from "@/features/chats/model";
import { StatusDot } from "@/components/ui/status-dot";
import { SubAgentPicture } from "@/features/chats/SubAgentPicture";
import {
  SubAgentPicturesContext,
  SubAgentsContext,
} from "@/features/chats/sub-agent-context";
import { ChatFilesContext } from "@/features/chats/files";
import { useNearViewport } from "@/features/attachments/use-near-viewport";
import { useNow } from "@/features/chats/use-now";
import { TicketNavigation } from "@/features/tickets/navigation";
import { StatusIcon } from "@/features/tickets/StatusIcon";

const STOPPERS = {
  person: "Stopped by you",
  ticketd: "Stopped by ticketd",
  main_agent: "Stopped by the main agent",
} as const;

/** Additional context for the row, when the harness reported it. */
function tooltipOf(
  row: ItemOf<"sub_agent">,
  record: SubAgent | undefined,
  title: string,
  detail: string | undefined,
) {
  return [
    title,
    detail,
    record?.type,
    record?.capabilities.model && record.model,
    row.status === "stopped" && row.stopped_by && STOPPERS[row.stopped_by],
  ]
    .filter(Boolean)
    .join(" · ");
}

function ticketAnchorLabel(ticket: SubAgentLinkedTicket) {
  return `Open ${ticket.reference} ${ticket.title}, ${statusWord(ticket)}${ticket.trashed ? goneWords("trashed") : ""}`;
}

/**
 * Up to 2 quiet sibling Ticket anchors (`StatusIcon` + `Reference`), plus a `+N`
 * overflow popover listing any remaining linked Tickets.
 */
function SubAgentTicketAnchors({
  tickets,
  agentTitle,
}: {
  tickets: readonly SubAgentLinkedTicket[];
  agentTitle: string;
}) {
  const openTicket = useContext(TicketNavigation);
  const [overflowOpen, setOverflowOpen] = useState(false);
  if (tickets.length === 0) return null;
  const inline = tickets.slice(0, 2);
  const overflow = tickets.slice(2);
  const open = (ticket: SubAgentLinkedTicket) => {
    setOverflowOpen(false);
    openTicket?.(ticket.reference);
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
            <StatusIcon
              status={ticket.status}
              own={ticket.project_status}
              size={12}
              decorative
            />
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
                  <StatusIcon
                    status={ticket.status}
                    own={ticket.project_status}
                    size={12}
                    decorative
                  />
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
  const clock = subAgentClock(item, now);
  const suffix = subAgentSuffix(item, record, now).filter(
    (part) =>
      part.text !== clock && !(item.status === "failed" && part.outcome),
  );
  const linkedTickets = record?.linked_tickets ?? [];
  const model = record?.capabilities.model ? record.model : undefined;
  const nested = branch?.descendantCount ?? 0;
  const latest = record?.runs === item.run;
  const pictures = useContext(SubAgentPicturesContext).get(item.sub_agent);
  const { chatId, preview } = useContext(ChatFilesContext);
  const [rowRef, near] = useNearViewport<HTMLDivElement>("pane");
  const selfWaiting = latest && Boolean(branch?.approval || branch?.question);
  const descendantWaiting =
    latest &&
    !selfWaiting &&
    Boolean(branch?.needsApproval || branch?.needsReply);
  const waiting = selfWaiting || descendantWaiting;
  const secondLine = subAgentSecondLine(item, record, {
    needsApproval: Boolean(branch?.approval),
    needsReply: Boolean(branch?.question),
  });
  const detail = secondLine.text;
  const hasRightText = Boolean(clock || suffix.length > 0);
  const description = [
    model && `${detailId}-model`,
    nested > 0 && `${detailId}-nested`,
    descendantWaiting && `${detailId}-nested-wait`,
    detail && detailId,
    hasRightText && `${detailId}-right`,
  ]
    .filter(Boolean)
    .join(" ");
  return (
    <div
      className="chat-subagent-row"
      ref={rowRef}
      data-anchor={`sub-agent:${item.id}`}
      data-state={item.status}
      data-running={running ? "" : undefined}
    >
      <Tooltip content={tooltipOf(item, record, title, detail)} side="right">
        <button
          type="button"
          className="chat-steps chat-subagent"
          data-sub-agent={item.id}
          data-state={item.status}
          data-running={running ? "" : undefined}
          data-waiting={waiting ? "" : undefined}
          aria-label={subAgentLabel(title, item, record, now)}
          aria-describedby={description || undefined}
          onClick={(event) => onOpen?.(item, event.currentTarget)}
        >
          <span className="chat-subagent-badge" aria-hidden="true">
            <Bot size={15} />
          </span>
          <span className="chat-subagent-lines">
            <span className="chat-step-words" data-line="">
              <span className="chat-subagent-title">{title}</span>
              {model && (
                <span
                  id={`${detailId}-model`}
                  className="chat-subagent-model sr-only"
                >
                  <span aria-hidden> · </span>
                  {model}
                </span>
              )}
              {nested > 0 && (
                <span className="chat-subagent-nested">
                  <span aria-hidden> · </span>
                  <span id={`${detailId}-nested`}>{nested} nested</span>
                  {descendantWaiting && (
                    <>
                      <span aria-hidden> · </span>
                      <span id={`${detailId}-nested-wait`}>
                        {branch?.needsApproval
                          ? "Needs your approval"
                          : "Needs your answer"}
                      </span>
                    </>
                  )}
                </span>
              )}
            </span>
            {detail && (
              <span
                id={detailId}
                className="chat-subagent-detail"
                data-tone={secondLine.tone}
              >
                {detail}
              </span>
            )}
          </span>
        </button>
      </Tooltip>
      <SubAgentTicketAnchors tickets={linkedTickets} agentTitle={title} />
      <span
        id={`${detailId}-right`}
        className="chat-subagent-right"
        aria-hidden="true"
      >
        {(clock || suffix.length > 0) && (
          <span className="chat-step-suffix">
            {clock && <span className="chat-subagent-time">{clock}</span>}
            {suffix.map((part) => (
              <Fragment key={part.text}>
                <span aria-hidden> · </span>
                <span data-outcome={part.outcome ? "" : undefined}>
                  {part.text}
                </span>
              </Fragment>
            ))}
          </span>
        )}
        {waiting ? (
          <StatusDot tone="attention" size={6} />
        ) : running ? (
          <Spinner size={12} />
        ) : item.status === "completed" &&
          record?.capabilities.end !== false ? (
          <Check size={14} className="chat-subagent-state-icon" />
        ) : item.status === "failed" ? (
          <X
            size={14}
            className="chat-subagent-state-icon chat-subagent-state-error"
          />
        ) : null}
      </span>
      {latest && near && chatId && preview && pictures?.length ? (
        <SubAgentPicture
          key={chatId}
          chatId={chatId}
          pictures={pictures}
          title={title}
        />
      ) : null}
    </div>
  );
});
