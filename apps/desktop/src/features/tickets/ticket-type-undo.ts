import type { StatusLine } from "@/components/ui/use-status-line";
import type { Ticket } from "@/lib/api/client";
import { ticketTypesClient } from "@/lib/api/ticket-types";

export function ticketTypeUndo(
  change: string,
  report: (tickets?: readonly Ticket[]) => Promise<void>,
  line: StatusLine,
) {
  const requestId = crypto.randomUUID();
  let replay = false;
  return async () => {
    const refreshOnly = replay;
    replay = true;
    const undone = await ticketTypesClient.undoChangeTickets(requestId, change);
    await report(refreshOnly ? undefined : undone.tickets);
    if (undone.skipped_tickets.length > 0) {
      line.show({
        message: `Kept later changes on ${undone.skipped_tickets.join(", ")}.`,
        wrap: true,
      });
    }
  };
}
