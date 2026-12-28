import type { StatusCounts, BrowseTicket } from "@/lib/api/client";
import { workflowStatuses } from "@/lib/statuses";
import {
  builtInBoardColumns,
  type BoardColumnSource,
  type BoardColumnSpec,
} from "./board-columns";

export type TicketGroup = Pick<BoardColumnSpec, "kind" | "name"> & {
  color: BoardColumnSpec["color"] | undefined;
  /** The column's ID: the kind's name, or a Project status. */
  status: string;
  /** Tickets of this status in the whole filtered result. */
  count: number;
  /** The part of the group on the page being shown. */
  tickets: BrowseTicket[];
};

/**
 * Buckets the shown page by status: the kinds, or one Project's statuses in its
 * order inside each kind, as the core pages them. The count is the core's count
 * of the whole result, never the page length; it can only trail the rows by one
 * refresh, so a row is never counted as fewer than the rows shown. Empty groups
 * are omitted.
 */
export function groupTickets(
  tickets: BrowseTicket[],
  counts: StatusCounts,
  shownAs: (ticket: BrowseTicket) => BrowseTicket = (ticket) => ticket,
  source: BoardColumnSource = builtInBoardColumns,
): TicketGroup[] {
  return [...source.columns]
    .sort(
      (a, b) =>
        workflowStatuses.indexOf(a.kind) - workflowStatuses.indexOf(b.kind),
    )
    .map((column) => {
      const shown = tickets.filter(
        (ticket) => source.columnOf(shownAs(ticket)) === column.id,
      );
      return {
        status: column.id,
        kind: column.kind,
        name: column.name,
        color: column.color,
        count: Math.max(source.total(counts, column), shown.length),
        tickets: shown,
      };
    })
    .filter((group) => group.count > 0 && group.tickets.length > 0);
}
