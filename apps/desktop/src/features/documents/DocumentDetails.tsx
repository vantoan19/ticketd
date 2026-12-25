import { FirstFew } from "./DocumentLinked";
import { openFirst } from "./linked-order";
import { Button } from "@/components/ui/button";
import { formatDateTime } from "@/lib/format";
import type { Document, DocumentSummary } from "./api";

/** The date and the time, in full: Details is where the list's "Wed" is spelled out. */
function DocumentDate({ value }: { value: string }) {
  return <time dateTime={value}>{formatDateTime(value)}</time>;
}

/**
 * The facts the meta line leaves out: when the Document was created and last changed, whether it
 * is listed in Documents, the Plans it supports, its tickets and the update it came from. Opened
 * from the reader's Details button or its "…" menu.
 */
export function DocumentDetails({
  document,
  createdAt,
  updatedAt,
  plans,
  tickets = [],
  onOpenTicket,
}: {
  document: Pick<Document, "origin_brief" | "origin_ticket" | "kept">;
  createdAt: string;
  updatedAt: string;
  plans: NonNullable<DocumentSummary["plans"]>;
  tickets?: DocumentSummary["tickets"];
  onOpenTicket?: (reference: string) => void;
}) {
  const supporting = plans.filter((plan) => !plan.spec);
  return (
    <dl className="document-details">
      <dt>Created</dt>
      <dd>
        <DocumentDate value={createdAt} />
      </dd>
      <dt>Updated</dt>
      <dd>
        <DocumentDate value={updatedAt} />
      </dd>
      <dt>Visibility</dt>
      <dd>
        {document.origin_brief
          ? document.kept
            ? "Kept in Documents"
            : "Hidden with its update"
          : "Shown in Documents"}
      </dd>
      {supporting.length > 0 && (
        <>
          <dt>Supports</dt>
          <dd>{supporting.map((plan) => plan.name).join(", ")}</dd>
        </>
      )}
      {tickets.length > 0 && (
        <>
          <dt className="knowledge-detail-tickets">Linked tickets</dt>
          <dd className="knowledge-detail-tickets">
            <FirstFew items={openFirst(tickets)}>
              {(shown) =>
                shown.map((ticket) => (
                  <Button
                    key={ticket.reference}
                    variant="link"
                    size="inline"
                    onClick={() => onOpenTicket?.(ticket.reference)}
                  >
                    {ticket.reference} {ticket.title}
                  </Button>
                ))
              }
            </FirstFew>
          </dd>
        </>
      )}
      {document.origin_ticket && (
        <>
          <dt>Origin</dt>
          <dd>
            <Button
              variant="link"
              size="inline"
              onClick={() => onOpenTicket?.(document.origin_ticket ?? "")}
            >
              {document.origin_ticket} · Update details
            </Button>
          </dd>
        </>
      )}
    </dl>
  );
}
