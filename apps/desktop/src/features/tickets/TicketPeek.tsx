import type { ReactNode } from "react";
import { TicketDescription } from "./TicketDescription";
import { withoutBom } from "./mention-passage";
import { useOpenTicket } from "./open-ticket";

export function TicketPeek({
  children,
  properties,
  beforeTitle,
  select,
  revision,
}: {
  children: ReactNode;
  properties?: ReactNode;
  beforeTitle?: ReactNode;
  onOpen: () => void;
  select: (
    reference: string,
    options?: import("@/features/tabs/record-tab-navigation").RecordClickOptions,
  ) => void;
  revision: number;
}) {
  const { record: ticket } = useOpenTicket();
  return (
    <>
      {beforeTitle}
      <h1 className="detail-title">{ticket.title}</h1>
      {properties}
      {children}
      <div className="editor-body" role="group" aria-label="Description">
        <h2 className="ticket-peek-heading">Description</h2>
        <div className="markdown-preview description-document">
          {ticket.body.trim() ? (
            <TicketDescription
              ticketId={ticket.id}
              source={withoutBom(ticket.body)}
              select={select}
              revision={revision}
              peek
            />
          ) : (
            <p className="ticket-no-description">No description</p>
          )}
        </div>
      </div>
    </>
  );
}
