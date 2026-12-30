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
import { WorkspaceEntityCard } from "./WorkspaceEntityCard";
import { receiptLayout } from "./receipt-results";
import "./rich-blocks.css";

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
        variant="result"
        gone={Boolean(change.gone) || !open}
        aria-label={`Open ${name}`}
        onClick={() => open?.(change.document_id)}
      >
        <FileText size={16} aria-hidden />
        <Tooltip content={name} overflowOnly>
          {title}
        </Tooltip>{" "}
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
  const { documents, shown, rest, ticketCards, ticketRowsReplaceReceipt } =
    receiptLayout(changes, turnKey);
  const first = shown[0]?.change;
  const rewrites = changes.filter(
    (change) => change.kind === "notes_rewritten",
  );
  const boards = new Set(rewrites.map((change) => change.board_id)).size;
  return (
    <div className="chat-records-group">
      {!ticketRowsReplaceReceipt && (first || rest > 0) && (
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
      {documents.map(({ change, search }) => (
        <DocumentRow key={change.document_id} change={change} search={search} />
      ))}
      {ticketCards.length > 0 && (
        <div className="rich-entity-list">
          {ticketCards.map((card) => (
            <div
              className="chat-result-ticket"
              key={card.reference}
              data-chat-search={
                ticketRowsReplaceReceipt ? card.search : undefined
              }
            >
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
