import type { Ticket } from "@/lib/api/client";

/**
 * Why the Ticket an Inbox entry names cannot be changed, or null when it can:
 * `undefined` is a Ticket not read yet, `null` one the core says is gone.
 * A reminder is the person's own and does not change the Ticket, so
 * `allowTrashed` lets a Ticket in Trash keep one (spec 4.6; the core allows it).
 */
export function ticketUnavailable(
  record: Ticket | null | undefined,
  { allowTrashed = false }: { allowTrashed?: boolean } = {},
): string | null {
  if (record === undefined) return "The Ticket is still loading.";
  if (record === null) return "The Ticket no longer exists.";
  return record.trashed && !allowTrashed
    ? "Restore the Ticket to reply or change it."
    : null;
}
