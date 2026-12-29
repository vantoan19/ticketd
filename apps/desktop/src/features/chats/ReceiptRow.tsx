import { Fragment, useContext } from "react";
import { ChevronRight, FileText, MessageSquareText } from "@/lib/icons";
import { RecordLink } from "@/components/ui/record-link";
import { DocumentNavigation } from "@/features/documents/navigation";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { TicketNavigation } from "@/features/tickets/navigation";
import type { RecordChange } from "@/features/chats/client";
import { goneWords } from "@/features/chats/model";
import { Tooltip } from "@/components/ui/tooltip";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { NoteSentence, RestoreNotes } from "./note-receipt";
import {
  WorkspaceEntityCard,
  type WorkspaceEntityCardProps,
} from "./WorkspaceEntityCard";
import "./rich-blocks.css";

type TicketCardEntry = {
  reference: string;
  title?: string | undefined;
  status?: string | undefined;
  projectStatus?: WorkspaceEntityCardProps["projectStatus"];
  summary?: string | undefined;
};

function ticketCardsFromChanges(changes: RecordChange[]): TicketCardEntry[] {
  const byRef = new Map<string, TicketCardEntry>();
  for (const change of changes) {
    if (change.kind !== "status" && change.kind !== "update") continue;
    if (change.gone) continue;
    const existing = byRef.get(change.reference);
    if (change.kind === "status") {
      const to = change.to_project_status?.name ?? change.to;
      const from = change.from_project_status?.name ?? change.from;
      const transition = from ? `${from} \u2192 ${to}` : to;
      byRef.set(change.reference, {
        reference: change.reference,
        title: change.title,
        status: change.to,
        projectStatus: change.to_project_status,
        summary: existing?.summary ?? transition,
      });
    } else {
      byRef.set(change.reference, {
        reference: change.reference,
        ...(existing?.title !== undefined && { title: existing.title }),
        ...(existing?.status !== undefined && { status: existing.status }),
        projectStatus: existing?.projectStatus,
        summary: change.excerpt,
      });
    }
  }
  return [...byRef.values()];
}

/** Whole sentences shown on the row before the rest folds under `N more`. */
const SHOWN = 2;

/** A status change shows its new status's icon, as ticket history does. */
function ChangeIcon({ change }: { change: RecordChange }) {
  if (change.kind === "status")
    return (
      <StatusIcon
        status={change.to}
        own={change.to_project_status}
        size={16}
        decorative
      />
    );
  if (change.kind === "update")
    return <MessageSquareText size={16} aria-hidden />;
  if (change.kind === "notes_added" || change.kind === "notes_rewritten")
    return <DesktopIcon name="Note" size={16} />;
  return <FileText size={16} aria-hidden />;
}

/** One verb-first sentence; the record in it opens. */
function Sentence({ change }: { change: RecordChange }) {
  const openTicket = useContext(TicketNavigation);
  const openDocument = useContext(DocumentNavigation);
  if (change.kind === "notes_added" || change.kind === "notes_rewritten")
    return <NoteSentence change={change} />;
  if (change.kind === "document" && change.gone)
    return (
      <>
        Created {change.title}
        {goneWords(change.gone)}
      </>
    );
  if (change.kind === "document")
    return (
      <>
        Created{" "}
        <RecordLink onClick={() => openDocument?.(change.document_id)}>
          {change.title}
        </RecordLink>
      </>
    );
  const reference = change.gone ? (
    // No longer there to open: the plain reference, then what became of it.
    <>
      <RecordLink gone reference={change.reference} />
      {goneWords(change.gone)}
    </>
  ) : (
    <RecordLink
      reference={change.reference}
      onClick={() => openTicket?.(change.reference)}
    />
  );
  return change.kind === "status" ? (
    <>
      Moved {reference} to {change.to_project_status?.name ?? change.to}
    </>
  ) : (
    <>Posted an update on {reference}</>
  );
}

function DocumentRow({
  change,
  search,
}: {
  change: Extract<RecordChange, { kind: "document" }>;
  search: string | undefined;
}) {
  const open = useContext(DocumentNavigation);
  const name = change.gone
    ? `${change.title}${goneWords(change.gone)}`
    : change.title;
  const title = <span className="chat-result-title">{name}</span>;
  return (
    <div className="chat-result-document" data-chat-search={search}>
      <RecordLink
        gone={Boolean(change.gone) || !open}
        aria-label={`Open ${name}`}
        onClick={() => open?.(change.document_id)}
      >
        <FileText size={16} aria-hidden />
        <Tooltip content={name} overflowOnly>
          {title}
        </Tooltip>
        <span className="chat-result-meta">Created</span>
      </RecordLink>
    </div>
  );
}

/**
 * What the agent changed in ticketd during a turn, as one 28px row under the
 * response (after the files row): the first sentence's icon, then verb-first
 * sentences joined by ` · `, at most two, then `N more`, which opens the
 * turn's fold, where every change is a step row. The changes are the host's net
 * list (a ticket's status moves netted into one), so "Moved T-12 to In review"
 * leads, not the step it passed through. Never folded itself, and
 * shown also when the turn failed or was stopped.
 */
export function ReceiptRow({
  changes,
  turnKey,
  onMore,
}: {
  /** What the host netted for the turn; not netted again here. */
  changes: RecordChange[];
  /** Turn identifier used to anchor Find in Chat matches to individual shown sentences. */
  turnKey?: string | undefined;
  /** Opens the turn's fold. */
  onMore: () => void;
}) {
  if (changes.length === 0) return null;
  const named = changes.map((change, index) => ({
    change,
    search:
      turnKey !== undefined && index < SHOWN
        ? `receipt-change:${turnKey}:${index}`
        : undefined,
  }));
  const shown = named
    .slice(0, SHOWN)
    .filter(({ change }) => change.kind !== "document");
  const first = shown[0]?.change;
  const rest = named
    .slice(SHOWN)
    .filter(({ change }) => change.kind !== "document").length;
  const rewrites = changes.filter((c) => c.kind === "notes_rewritten");
  const boards = new Set(rewrites.map((change) => change.board_id)).size;
  const ticketCards = ticketCardsFromChanges(changes);
  const cardsSayIt =
    rest === 0 &&
    shown.length > 0 &&
    shown.every(
      ({ change }) =>
        (change.kind === "status" || change.kind === "update") && !change.gone,
    );
  return (
    <div className="chat-records-group">
      {!cardsSayIt && (first || rest > 0) && (
        <div className="chat-records">
          {first && <ChangeIcon change={first} />}
          <span className="chat-records-items">
            {shown.map(({ change, search }, index) => (
              <Fragment key={index}>
                {index > 0 && " · "}
                <span data-chat-search={search}>
                  <Sentence change={change} />
                </span>
              </Fragment>
            ))}
          </span>
          {/* Every rewrite, those under "N more" too. A button that the row does
            not explain says what it puts back. */}
          {rewrites.map((change, index) => (
            <RestoreNotes
              key={index}
              change={change}
              named={rewrites.length > 1 || change !== first}
              onBoard={boards > 1}
            />
          ))}
          {rest > 0 && (
            // Inline text, not a Button: it reads as a link inside the sentence.
            <button
              type="button"
              className="chat-records-ref chat-records-more"
              onClick={onMore}
            >
              {rest} more
              <ChevronRight size={14} aria-hidden />
            </button>
          )}
        </div>
      )}
      {named.map(({ change, search }) =>
        change.kind === "document" ? (
          <DocumentRow
            key={change.document_id}
            change={change}
            search={search}
          />
        ) : null,
      )}
      {ticketCards.length > 0 && (
        <div className="rich-entity-list">
          {ticketCards.map((card) => (
            <div className="chat-result-ticket" key={card.reference}>
              {cardsSayIt &&
                shown.map(({ change, search }) =>
                  search &&
                  (change.kind === "status" || change.kind === "update") &&
                  change.reference === card.reference ? (
                    <span
                      key={search}
                      className="sr-only"
                      data-chat-search={search}
                    />
                  ) : null,
                )}
              <WorkspaceEntityCard
                row
                reference={card.reference}
                title={card.title}
                status={card.status}
                projectStatus={card.projectStatus}
                summary={card.summary}
              />
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
