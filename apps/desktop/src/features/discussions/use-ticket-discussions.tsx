/** Discussions on a Ticket, its description and its updates. */
import { useCallback, useMemo } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { DiscussionSource } from "@/lib/api/discussions";
import { ticketSurface } from "./surface";
import { useDiscussions } from "./use-document-discussions";

const saved = async () => {};

export function useTicketDiscussions({
  ticketId,
  title,
  reloadKey,
  column,
  readOnly,
  active = true,
  onReturnToUpdate,
  onOpenTicket,
}: {
  onOpenTicket?: ((reference: string) => void) | undefined;
  onReturnToUpdate: (activityId: string) => void;
  /** Null while the Ticket is not the one in view. */
  ticketId: string | null;
  reloadKey: string;
  title: string;
  /** The reading column holding the description and the updates. */
  column: HTMLElement | null;
  readOnly: boolean;
  /** False while the Ticket page is kept mounted out of view. */
  active?: boolean;
}) {
  const source = useMemo<DiscussionSource | null>(
    () => (ticketId ? { kind: "ticket", id: ticketId } : null),
    [ticketId],
  );
  const surface = useMemo(
    () => ticketSurface(ticketId ?? "", column),
    [ticketId, column],
  );
  const { button, panel, marks, comment, openWhole } = useDiscussions({
    source,
    title,
    reloadKey,
    root: column,
    surface,
    whole: "Ticket",
    readOnly,
    active,
    beforeWrite: saved,
    onReturnToUpdate,
    onOpenTicket,
  });
  const commentOnUpdate = useCallback(
    (activityId: string) =>
      comment({ kind: "ticket_update", id: `${ticketId}/${activityId}` }),
    [comment, ticketId],
  );
  const whole = openWhole && (
    <Button type="button" variant="edge" size="control" onClick={openWhole}>
      <DesktopIcon name="MessageSquare" />
      Discuss whole Ticket
    </Button>
  );
  return { button, panel, marks, whole, comment: commentOnUpdate };
}
