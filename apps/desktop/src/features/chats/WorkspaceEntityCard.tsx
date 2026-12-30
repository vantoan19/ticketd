import { useContext, useLayoutEffect } from "react";
import { cn } from "cn";
import { Button } from "@/components/ui/button";
import { Tooltip } from "@/components/ui/tooltip";
import { Reference } from "@/components/ui/reference";
import { SentLinksContext } from "@/features/chats/files";
import type { Gone } from "@/features/chats/client";
import { goneWords } from "@/features/chats/model";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { TicketNavigation } from "@/features/tickets/navigation";
import {
  isPromoteClick,
  type RecordClickOptions,
} from "@/features/tabs/record-tab-navigation";
import { useTicket } from "@/features/tickets/open-ticket/use-ticket";
import { ReadsContext } from "@/lib/workspace-reads/reads-context";
import { linkedReceiptTicket, ticketResultWords } from "./receipt-results";
import { ChatSearchContext } from "./use-chat-search";
import "./rich-blocks.css";

export type WorkspaceEntityCardProps = {
  reference: string;
  title?: string | undefined;
  status?: string | undefined;
  /** The status's name and color in the ticket's Project. */
  projectStatus?: { name: string; color: string } | undefined;
  project?: string | undefined;
  summary?: string | undefined;
  gone?: Gone | null | undefined;
  onOpen?:
    ((reference: string, options?: RecordClickOptions) => void) | undefined;
  className?: string | undefined;
  row?: boolean | undefined;
  searchAnchor?: string | undefined;
};

// A ticket may add its title or status after the row's Workspace read resolves.
function TicketResultSearchText({
  anchor,
  text,
}: {
  anchor: string;
  text: string;
}) {
  const index = useContext(ChatSearchContext)?.indexTicketResult;
  useLayoutEffect(() => index?.(anchor, text), [anchor, index, text]);
  return null;
}

function WorkspaceEntityCardView({
  reference,
  title,
  status,
  projectStatus,
  project,
  summary,
  gone,
  onOpen,
  className,
  row,
  searchAnchor,
}: WorkspaceEntityCardProps) {
  const openTicket = useContext(TicketNavigation);
  const open = onOpen ?? openTicket;
  const resolvedTitle = title?.trim() || reference;
  const resolvedStatus = status?.trim() || (gone ? "Canceled" : "Todo");
  const goneSuffix = gone ? goneWords(gone).trim() : "";

  if (row) {
    const words = ticketResultWords({
      reference,
      title,
      status,
      projectStatus,
      summary,
      gone,
    });
    const body = (
      <>
        {searchAnchor && (
          <TicketResultSearchText
            anchor={searchAnchor}
            text={words.searchText}
          />
        )}
        <StatusIcon
          status={resolvedStatus}
          own={projectStatus}
          size={16}
          decorative
        />
        <Tooltip content={words.title} overflowOnly>
          <span className="chat-result-title">{words.title}</span>
        </Tooltip>{" "}
        <span className="chat-result-meta">{words.reference}</span>{" "}
        {words.detail && (
          <span className="chat-result-meta chat-result-status">
            {words.detail}
          </span>
        )}
      </>
    );
    return gone || !open ? (
      <div data-chat-result-row="" data-gone={gone ? "" : undefined}>
        {body}
      </div>
    ) : (
      <button
        type="button"
        data-chat-result-row=""
        aria-label={`Open ${reference}`}
        aria-description={`${resolvedTitle}, ${projectStatus?.name ?? resolvedStatus}`}
        onClick={(event) =>
          open(reference, isPromoteClick(event) ? { promote: true } : undefined)
        }
      >
        {body}
      </button>
    );
  }

  return (
    <div
      className={cn("rich-entity-card", className)}
      data-gone={gone ? "" : undefined}
      role="group"
      aria-label={`${reference} ${resolvedTitle}`}
    >
      <span className="rich-entity-icon" aria-hidden="true">
        <StatusIcon
          status={resolvedStatus}
          own={projectStatus}
          size={16}
          decorative
        />
      </span>
      <div className="rich-entity-body">
        <div className="rich-entity-meta">
          <Reference>{reference}</Reference>
          {status && <span>{projectStatus?.name ?? status}</span>}
          {project && <span className="rich-entity-project">{project}</span>}
          {goneSuffix && <span>{goneSuffix}</span>}
        </div>
        <div className="rich-entity-title">{resolvedTitle}</div>
        {summary && <div className="rich-entity-summary">{summary}</div>}
      </div>
      {!gone && (
        <span className="rich-entity-open">
          <Button
            type="button"
            variant="ghost"
            size="compact-caption"
            aria-label={`Open ${reference}`}
            onClick={(event) => {
              if (isPromoteClick(event)) {
                open?.(reference, { promote: true });
              } else {
                open?.(reference);
              }
            }}
          >
            <span>Open</span>
            <span aria-hidden="true">▸</span>
          </Button>
        </span>
      )}
    </div>
  );
}

function EnrichedWorkspaceEntityCard(props: WorkspaceEntityCardProps) {
  const shouldRead =
    !props.gone && (!props.title || !props.status || !props.summary);
  const ticket = useTicket(shouldRead ? props.reference : null).value;
  const gone = props.gone ?? (ticket?.trashed ? "trashed" : undefined);
  const title = props.title ?? ticket?.title;
  const status = props.status ?? ticket?.status;
  const summary = props.summary ?? ticket?.progress_summary?.brief?.text;
  const projectStatus = props.status
    ? props.projectStatus
    : ticket?.project_status;

  return (
    <WorkspaceEntityCardView
      reference={props.reference}
      onOpen={props.onOpen}
      className={props.className}
      row={props.row}
      searchAnchor={props.searchAnchor}
      project={props.project}
      projectStatus={projectStatus}
      {...(title !== undefined && { title })}
      {...(status !== undefined && { status })}
      {...(summary !== undefined && { summary })}
      {...(gone !== undefined && { gone })}
    />
  );
}

/**
 * Compact hairline card for a ticket entity in transcript Markdown or mutation
 * receipts, enriching status and title from Chat links or Workspace reads.
 */
export function WorkspaceEntityCard(props: WorkspaceEntityCardProps) {
  const { links, trashed } = useContext(SentLinksContext);
  const hasReads = useContext(ReadsContext) !== null;
  const linkedTicket = linkedReceiptTicket(links, props.reference);
  const gone =
    props.gone ??
    (linkedTicket && trashed.includes(linkedTicket.id) ? "trashed" : undefined);
  const title = props.title ?? linkedTicket?.title;
  const status = props.status ?? linkedTicket?.status;
  const projectStatus = props.status
    ? props.projectStatus
    : linkedTicket?.project_status;

  if (hasReads) {
    return (
      <EnrichedWorkspaceEntityCard
        {...props}
        {...(title !== undefined && { title })}
        {...(status !== undefined && { status })}
        projectStatus={projectStatus}
        {...(gone !== undefined && { gone })}
      />
    );
  }

  return (
    <WorkspaceEntityCardView
      {...props}
      {...(title !== undefined && { title })}
      {...(status !== undefined && { status })}
      projectStatus={projectStatus}
      {...(gone !== undefined && { gone })}
    />
  );
}
