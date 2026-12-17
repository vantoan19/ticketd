import { useState } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";
import { describeFailure } from "@/lib/api/describe-failure";
import { attachments, type Attachment } from "@/lib/api/attachments";
import type { Ticket } from "@/lib/api/client";
import type { TicketAttachmentsState } from "./use-ticket-attachments";

/**
 * Detaches a file from the ticket at once, with Undo. Shared by the viewer's
 * "…" and a card's right-click menu so both act and say the same.
 */
export function useDetachFile({
  ticket,
  state,
  onDetached,
  fallbackFocus,
}: {
  ticket: Ticket;
  state: TicketAttachmentsState;
  /** The file is gone from the ticket: close what showed it. */
  onDetached: () => void;
  /** Where focus goes when the card that held it is gone (the Files heading). */
  fallbackFocus?: (() => HTMLElement | null) | undefined;
}) {
  const [busy, setBusy] = useState(false);
  const statusLine = useStatusLine();
  const { setError, changed } = state;
  async function detach(file: Attachment) {
    setBusy(true);
    setError(null);
    try {
      await attachments.setTicket(
        ticket.reference,
        file.id,
        false,
        crypto.randomUUID(),
      );
      onDetached();
      const refreshed = changed();
      // The viewer returns focus to the card that opened it, which is still on
      // screen until the files are read again. If that was the detached file the
      // card goes then, and focus with it: land on the heading instead.
      void refreshed.then(() => {
        const active = document.activeElement;
        if (!active || active === document.body)
          fallbackFocus?.()?.focus({ preventScroll: true });
      });
      const restoreId = crypto.randomUUID();
      statusLine.show({
        message: `Detached ${file.display_name}`,
        undo: async () => {
          await attachments.setTicket(
            ticket.reference,
            file.id,
            true,
            restoreId,
          );
          changed();
        },
      });
    } catch (reason) {
      setError(describeFailure(reason, "detach the file"));
    } finally {
      setBusy(false);
    }
  }
  return { busy, detach };
}
