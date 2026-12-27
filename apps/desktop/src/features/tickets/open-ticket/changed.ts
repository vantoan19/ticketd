import { useCallback } from "react";
import type { Ticket } from "@/lib/api/client";
import { useWrote, type Fill, type Returned } from "@/lib/workspace-reads";

/** What a write returned: one Ticket, several, or nothing. */
export type ReturnedTickets = Ticket | readonly Ticket[] | null | undefined;

/**
 * The write report for Ticket writes, called once after the write succeeded:
 * `changed(returned, fills)`.
 *
 * - `returned` is every Ticket the write returned. The reads module shows them
 *   at once, matching by id: the Open Ticket and each loaded row of every cached
 *   List. Membership, ordering and counts wait for the re-read; a later read of
 *   a Ticket replaces it.
 * - `fills` is what the write set that no Ticket carries, built by the part of
 *   the page that owns it (`followingFill`, `editedUpdateFills`, the Document
 *   link fills), so a section shows its own write through the cache instead of
 *   keeping a copy. A filled value stays through a failed re-read, and the next
 *   good read replaces it.
 *
 * Then it makes what is on screen current. Never rejects. `changed()` with no
 * arguments reports a write that returned nothing.
 */
export function useTicketChanged(): (
  returned?: ReturnedTickets,
  fills?: readonly Fill[],
) => Promise<void> {
  const wrote = useWrote();
  return useCallback(
    (returned, fills) => {
      const report: Returned = {
        ...(returned && { ticket: returned }),
        ...(fills && { fills }),
      };
      return wrote(report);
    },
    [wrote],
  );
}
