import { useRef, useState } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";
import type { BrowseTicket } from "@/lib/api/client";
import { describeFailure } from "@/lib/api/describe-failure";
import { ticketTypesClient } from "@/lib/api/ticket-types";
import { editingBlockedReason, useWorkspaceState } from "@/lib/workspace-state";
import { useTicketChanged } from "./open-ticket";
import { ticketTypeUndo } from "./ticket-type-undo";

export function useTicketTypeChange(record: BrowseTicket) {
  const report = useTicketChanged();
  const line = useStatusLine();
  const blocked = editingBlockedReason(useWorkspaceState()) !== null;
  const writing = useRef(false);
  const [pending, setPending] = useState(false);

  async function change(
    value: string,
    name: string,
    requestId: string,
    retry = false,
  ) {
    if (writing.current || blocked || record.trashed) return;
    writing.current = true;
    setPending(true);
    try {
      const result = await ticketTypesClient.changeTickets(requestId, {
        tickets: [record.reference],
        ticket_type: value || null,
      });
      await report(retry ? undefined : result.tickets);
      line.show({
        message: value
          ? `Set ${record.reference} to ${name}`
          : `Cleared the type on ${record.reference}`,
        undo: ticketTypeUndo(result.change, report, line),
      });
    } catch (reason) {
      const failure = describeFailure(reason, "change the ticket type");
      line.show({
        message: `${failure.title}. ${failure.sentence}`,
        details: failure.details,
        tone: "error",
        ...(failure.action === "retry" && {
          action: {
            label: "Retry",
            run: () => change(value, name, requestId, true),
          },
        }),
      });
    } finally {
      writing.current = false;
      setPending(false);
    }
  }

  return {
    pending,
    blocked,
    choose(value: string, name: string) {
      if (value !== (record.ticket_type?.id ?? ""))
        void change(value, name, crypto.randomUUID());
    },
  };
}
