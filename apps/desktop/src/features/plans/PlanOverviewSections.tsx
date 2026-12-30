import { useId, useState, type ReactNode } from "react";
import { ArrowUpRight, MessageSquare, Paperclip } from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { Disclosure } from "@/components/ui/disclosure";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuLabel,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Reference } from "@/components/ui/reference";
import { Time } from "@/components/ui/time";
import {
  agentTask,
  liveTicketAgents,
  ticketAgentRequests,
  type TicketAgent,
  type TicketAgentRequest,
} from "@/features/chats/ticket-agents";
import { useChatRequests } from "@/features/chats/use-chats";
import { useTicketAgentDigest } from "@/features/chats/use-ticket-agents";
import { useChatAboutTicket } from "@/features/chats/use-ticket-chats";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { statusWord } from "@/lib/statuses";
import { TicketAgentSignal } from "@/features/tickets/TicketAgentSignal";
import { TicketAgentChoice } from "@/features/tickets/TicketAgentMenu";
import {
  agentTarget,
  openAgentChat,
} from "@/features/tickets/ticket-agent-state";
import type { PlanChoice } from "@/features/tickets/ticket-actions-support";
import type { Project } from "@/lib/api/client";
import type { PlanTicketFiles, View } from "@/lib/api/plans";
import { firstSentence } from "@/lib/plain-text";
import type { PlanOverviewWork } from "./plan-overview-work";
import { PlanTicketMenu } from "./PlanTicketMenu";
import {
  isPromoteClick,
  type RecordClickOptions,
} from "@/features/tabs/record-tab-navigation";
import "./plan-overview-work.css";

type WorkSections = PlanOverviewWork["sections"];
type WorkItem = WorkSections[keyof WorkSections][number];
type OpenTicket = (
  reference: string,
  trigger?: HTMLElement,
  options?: RecordClickOptions,
) => void;
type AIWork = { agents: TicketAgent[]; requests: TicketAgentRequest[] };

export function PlanOverviewSections({
  planId,
  plans,
  work,
  updates,
  statusSince,
  projects,
  selected,
  onOpen,
  files,
  onOpenFiles,
}: {
  planId: string;
  plans: readonly PlanChoice[];
  work: PlanOverviewWork;
  updates: View["latest_updates"];
  statusSince: View["status_since"];
  projects: readonly Project[];
  selected: string | null;
  onOpen: OpenTicket;
  files: ReadonlyMap<string, PlanTicketFiles>;
  onOpenFiles: (group: PlanTicketFiles) => void;
}) {
  const { inReview, inProgress, ready, blocked, held, done, notCounted } =
    work.sections;
  const digest = useTicketAgentDigest();
  const liveWork = new Map<string, AIWork>();
  const pending: WorkItem[] = [];
  const subtickets = new Map<string, number>();
  for (const item of Object.values(work.sections).flat()) {
    const { ticket } = item;
    const parent = ticket.parent?.reference;
    if (parent) subtickets.set(parent, (subtickets.get(parent) ?? 0) + 1);
    if (!ticket.id) continue;
    const agents = liveTicketAgents(digest?.get(ticket.id));
    if (!agents.length) continue;
    const requests = ticketAgentRequests(agents);
    liveWork.set(ticket.reference, { agents, requests });
    if (requests.length) pending.push(item);
  }
  const ordinary = (items: WorkItem[]) =>
    items.filter(
      ({ ticket }) => !liveWork.get(ticket.reference)?.requests.length,
    );
  const waiting = ordinary(blocked);
  const sections = [
    {
      // Design v4 names the group by its status; a pending request in
      // another status still leads it.
      label: "In review",
      items: [...pending, ...ordinary(inReview)],
    },
    { label: "In progress", items: ordinary(inProgress) },
    { label: "Ready", items: ordinary(ready) },
    {
      label: "Blocked",
      items: waiting,
      folded: waiting.length > 3,
    },
    { label: "Held by source", items: ordinary(held) },
    {
      label: "Done",
      items: ordinary(done),
      folded: true,
      extra: ordinary(notCounted),
    },
  ];
  const rows = (items: readonly WorkItem[]) => (
    <FoldedRows
      selectedAt={items.findIndex(
        ({ ticket }) => ticket.reference === selected,
      )}
    >
      {items.map((item) => (
        <PlanOverviewRow
          key={item.ticket.reference}
          planId={planId}
          plans={plans}
          projects={projects}
          item={item}
          brief={updates[item.ticket.reference]?.brief.text ?? ""}
          timestamp={statusSince[item.ticket.reference]}
          subtickets={subtickets.get(item.ticket.reference) ?? 0}
          folder={
            projects.find(
              (project) =>
                project.id === item.ticket.project_id && !project.archived,
            )?.path ?? null
          }
          selected={selected === item.ticket.reference}
          onOpen={onOpen}
          files={files.get(item.ticket.reference)}
          onOpenFiles={onOpenFiles}
          live={liveWork.get(item.ticket.reference)}
        />
      ))}
    </FoldedRows>
  );

  const everyTicketDone =
    done.length > 0 &&
    [inReview, inProgress, ready, blocked, held].every((g) => !g.length) &&
    !pending.length;
  return sections.map(({ label, items, folded, extra }) => {
    if (!items.length && !extra?.length) return null;
    const content = (
      <>
        {items.length > 0 && rows(items)}
        {extra && extra.length > 0 && <NotCounted>{rows(extra)}</NotCounted>}
      </>
    );
    return folded ? (
      <FoldedWorkSection
        key={label}
        label={label}
        count={items.length}
        selection={
          [...items, ...(extra ?? [])].some(
            ({ ticket }) => ticket.reference === selected,
          )
            ? selected
            : null
        }
        note={
          label === "Done" && everyTicketDone
            ? "Every ticket in this Plan is done."
            : undefined
        }
      >
        {content}
      </FoldedWorkSection>
    ) : (
      <WorkSection key={label} label={label} count={items.length}>
        {content}
      </WorkSection>
    );
  });
}

/** Eight tickets of a group first; a single extra one is shown, not folded. */
function FoldedRows({
  selectedAt,
  children,
}: {
  selectedAt: number;
  children: ReactNode[];
}) {
  const [all, setAll] = useState(false);
  const rest = children.length > 9 ? children.length - 8 : 0;
  // The open ticket's row never hides.
  const open = all || selectedAt >= 8;
  return (
    <>
      <ul className="plan-overview-ticket-rows" role="list">
        {open || !rest ? children : children.slice(0, 8)}
      </ul>
      {rest > 0 && (
        <div className="plan-overview-more">
          <Button
            type="button"
            variant="ghost"
            size="quiet"
            aria-expanded={open}
            onClick={() => setAll(!open)}
          >
            {open ? "Show fewer" : `Show ${rest.toLocaleString("en-US")} more`}
          </Button>
        </div>
      )}
    </>
  );
}

function WorkSection({
  label,
  count,
  children,
}: {
  label: string;
  count: number;
  children: ReactNode;
}) {
  const title = useId();
  return (
    <section aria-labelledby={title}>
      <h2 className="plan-overview-section-heading plan-overview-work-heading">
        <span id={title}>{label}</span>
        <Count>{count}</Count>
      </h2>
      {children}
    </section>
  );
}

function FoldedWorkSection({
  label,
  count,
  selection,
  note,
  children,
}: {
  label: string;
  count: number;
  selection: string | null;
  /** Said under the closed fold, so a Plan with nothing left reads as finished. */
  note?: string | undefined;
  children: ReactNode;
}) {
  const title = useId();
  const [open, setOpen] = useState(selection !== null);
  const [lastSelection, setLastSelection] = useState(selection);
  if (selection !== lastSelection) {
    setLastSelection(selection);
    // Detail navigation and the progress strip can open a ticket in a fold.
    if (selection !== null) setOpen(true);
  }
  return (
    <section aria-labelledby={title} className="plan-overview-folded-section">
      <Disclosure
        label={<span id={title}>{label}</span>}
        aria-label={`${label} ${count}`}
        count={count}
        open={open}
        onOpenChange={setOpen}
      >
        <div className="plan-overview-folded-rows" aria-hidden={!open}>
          {children}
        </div>
      </Disclosure>
      {note && !open && <p className="plan-overview-fold-note">{note}</p>}
    </section>
  );
}

function NotCounted({ children }: { children: ReactNode }) {
  const title = useId();
  return (
    <section className="plan-overview-not-counted" aria-labelledby={title}>
      <h3 id={title}>Not counted</h3>
      {children}
    </section>
  );
}

function PlanOverviewRow({
  planId,
  plans,
  projects,
  item: { ticket, group, unblocks, waitsOn },
  brief,
  timestamp,
  subtickets,
  folder,
  selected,
  onOpen,
  files,
  onOpenFiles,
  live,
}: {
  planId: string;
  plans: readonly PlanChoice[];
  projects: readonly Project[];
  item: WorkItem;
  brief: string;
  timestamp: string | undefined;
  subtickets: number;
  folder: string | null;
  selected: boolean;
  onOpen: OpenTicket;
  files: PlanTicketFiles | undefined;
  onOpenFiles: (group: PlanTicketFiles) => void;
  live: AIWork | undefined;
}) {
  const chat = useChatAboutTicket(
    !live && group === "Ready" && ticket.id
      ? { ...ticket, id: ticket.id, trashed: false }
      : undefined,
    folder,
  );
  const noteId = useId();
  const metaId = useId();
  const firstAgent = live?.agents[0];
  const requests = live?.requests ?? [];
  const note =
    requests.length > 1
      ? ""
      : (requests[0]?.summary ??
        (firstAgent
          ? agentTask(firstAgent)
          : group === "In review" || group === "In progress"
            ? firstSentence(brief)
            : ""));
  const blocker = group === "Blocked" ? waitsOn[0] : undefined;
  let meta = "";
  if (blocker) {
    const more = waitsOn.length - 1;
    meta = `Waiting on ${blocker.reference}${more ? ` +${more}` : ""}`;
  } else if (group === "Ready") {
    if (subtickets) meta = `Parent of ${subtickets}`;
    else if (unblocks) meta = `Unblocks ${unblocks}`;
    else meta = "No open blockers";
  }
  const name = [
    `${ticket.reference} ${ticket.title}`,
    blocker
      ? `Blocked by ${waitsOn
          .map(
            ({ reference, title, trashed }) =>
              `${reference} ${title}${trashed ? " (in Trash)" : ""}`,
          )
          .join(", ")}`
      : group === "Not counted"
        ? ticket.status
        : group,
  ]
    .filter(Boolean)
    .join(", ");

  return (
    <PlanTicketMenu
      member={ticket}
      planId={planId}
      projects={projects}
      plans={plans}
      open={selected}
      onOpen={() => onOpen(ticket.reference)}
    >
      <li
        className="plan-overview-ticket-row"
        data-selected={selected ? "" : undefined}
      >
        <button
          type="button"
          aria-label={name}
          aria-describedby={
            [(note || live) && noteId, meta && !blocker && metaId]
              .filter(Boolean)
              .join(" ") || undefined
          }
          aria-current={selected || undefined}
          data-overview-reference={ticket.reference}
          className="plan-overview-row-open plan-overview-ticket-row-button"
          onClick={(event) =>
            onOpen(ticket.reference, event.currentTarget, {
              promote: isPromoteClick(event),
            })
          }
        >
          <StatusIcon
            status={ticket.status}
            own={ticket.project_status}
            className="plan-overview-row-status"
            size={14}
            decorative
          />
          <Reference>{ticket.reference}</Reference>{" "}
          <span className="plan-overview-row-title">
            {ticket.title}
            {statusWord(ticket) !== ticket.status && (
              <span className="ticket-row-own">{statusWord(ticket)}</span>
            )}
          </span>
          {meta && (
            <span
              className="plan-overview-row-meta"
              id={metaId}
              data-blocker={blocker ? "" : undefined}
            >
              {meta}
            </span>
          )}
          {(note || live) && (
            <span className="plan-overview-row-note" id={noteId}>
              {live ? (
                <span className="plan-overview-live-note">
                  <TicketAgentSignal agents={live.agents} requests={requests} />
                  {note && <span className="truncate">{note}</span>}
                </span>
              ) : (
                note
              )}
            </span>
          )}
        </button>
        {!requests.length &&
          files &&
          (group === "In review" || group === "In progress") && (
            <Button
              type="button"
              variant="ghost"
              size="card"
              className="min-h-6 min-w-8"
              data-overview-files=""
              aria-label={`${files.files.length} ${files.files.length === 1 ? "file" : "files"} for ${ticket.reference}`}
              onClick={() => onOpenFiles(files)}
            >
              <span className="inline-flex items-center gap-1 px-1">
                <Paperclip data-icon="inline-start" aria-hidden="true" />
                <Count>{files.files.length}</Count>
              </span>
            </Button>
          )}
        {requests.length > 0 && (
          <PlanRequestAction reference={ticket.reference} requests={requests} />
        )}
        {chat && (
          <Button
            type="button"
            variant="ghost"
            size="compact"
            data-overview-action=""
            aria-label={`Start in Chat: ${ticket.reference}`}
            onClick={chat}
          >
            <MessageSquare data-icon="inline-start" aria-hidden="true" />
            Start in Chat
          </Button>
        )}
        {timestamp && (
          <span className="plan-overview-row-time">
            <Time value={timestamp} format="compact" />
          </span>
        )}
      </li>
    </PlanTicketMenu>
  );
}

function PlanRequestAction({
  reference,
  requests,
}: {
  reference: string;
  requests: TicketAgentRequest[];
}) {
  const { requestChat } = useChatRequests();
  const open = ({ agent, id }: TicketAgentRequest) =>
    requestChat(openAgentChat(agentTarget(agent, id), reference, true));
  const first = requests[0];
  if (!first) return null;
  if (requests.length === 1)
    return (
      <Button
        variant="outline"
        size="compact"
        data-overview-request=""
        aria-label={`Open request for ${reference}`}
        onClick={() => open(first)}
      >
        Open request
        <ArrowUpRight data-icon="inline-end" aria-hidden />
      </Button>
    );
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="outline"
          size="compact"
          data-overview-request=""
          aria-label={`Review ${requests.length} requests for ${reference}`}
        >
          Review {requests.length} requests
          <ArrowUpRight data-icon="inline-end" aria-hidden />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent
        aria-label="Pending requests"
        className="w-70 max-w-(--radix-dropdown-menu-content-available-width)"
        align="end"
      >
        <DropdownMenuLabel>Pending requests</DropdownMenuLabel>
        <DropdownMenuGroup>
          {requests.map((request) => (
            <TicketAgentChoice
              key={request.id ?? `${request.agent.id}:${request.kind}`}
              agent={request.agent}
              request={request}
              onSelect={() => open(request)}
            />
          ))}
        </DropdownMenuGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
