import { useState } from "react";
import type { Ticket } from "@/lib/api/client";
import { TestOpenTicket } from "@/features/tickets/open-ticket/testing";
import { Evidence } from "./Evidence";

/** A Ticket with this reference, for tests of sections inside an Open Ticket. */
const ticketNamed = (reference: string, projectId: string | null): Ticket => ({
  id: reference,
  reference,
  title: "Work",
  status: "Todo",
  trashed: false,
  body: "",
  project_id: projectId,
  plan_id: null,
  availability: null,
  tags: [],
  parent: null,
  children: [],
  prerequisites: [],
});

/** The Evidence section of the Ticket `reference`, inside a fresh Open Ticket. */
export function OpenEvidence({
  reference,
  projectId = null,
  ...props
}: { reference: string; projectId?: string | null } & Omit<
  Parameters<typeof Evidence>[0],
  "trashed"
> & {
    trashed?: boolean;
  }) {
  const [addRequest, setAddRequest] = useState(0);
  const [addTrigger, setAddTrigger] = useState<HTMLButtonElement | null>(null);
  return (
    <TestOpenTicket ticket={ticketNamed(reference, projectId)}>
      {!props.trashed && (
        <button
          type="button"
          ref={setAddTrigger}
          onClick={() => setAddRequest((count) => count + 1)}
        >
          Add evidence
        </button>
      )}
      <Evidence
        trashed={false}
        addRequest={addRequest}
        addTrigger={addTrigger}
        {...props}
      />
    </TestOpenTicket>
  );
}
