import type { StatusCounts, BrowseTicket } from "@/lib/api/client";
import type { TicketTypeRef } from "@/lib/api/ticket-type-ref";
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
  const byColumn = new Map<string, BrowseTicket[]>();
  for (const ticket of tickets) {
    const id = source.columnOf(shownAs(ticket));
    const shown = byColumn.get(id);
    if (shown) shown.push(ticket);
    else byColumn.set(id, [ticket]);
  }
  return [...source.columns]
    .sort(
      (a, b) =>
        workflowStatuses.indexOf(a.kind) - workflowStatuses.indexOf(b.kind),
    )
    .flatMap((column) => {
      const shown = byColumn.get(column.id);
      return shown
        ? [
            {
              status: column.id,
              kind: column.kind,
              name: column.name,
              color: column.color,
              count: Math.max(source.total(counts, column), shown.length),
              tickets: shown,
            },
          ]
        : [];
    });
}

type TypeCount = NonNullable<StatusCounts["ticket_types"]>[number];

export function groupTicketsByType(
  tickets: BrowseTicket[],
  counts: readonly TypeCount[],
  shownAs: (ticket: BrowseTicket) => BrowseTicket,
) {
  const byType = new Map<
    string | null,
    {
      type: TicketTypeRef | null;
      count: number;
      tickets: BrowseTicket[];
    }
  >();
  for (const { ticket_type: type, count } of counts)
    byType.set(type?.id ?? null, { type, count, tickets: [] });
  for (const ticket of tickets) {
    const type = shownAs(ticket).ticket_type ?? null;
    const id = type?.id ?? null;
    const group = byType.get(id);
    if (group) group.tickets.push(ticket);
    else byType.set(id, { type, tickets: [ticket], count: 0 });
  }
  const untyped = byType.get(null);
  byType.delete(null);
  return [...byType.values(), ...(untyped ? [untyped] : [])]
    .filter(({ tickets }) => tickets.length)
    .map(({ type, tickets, count }) => ({
      status: `type:${type?.id ?? ""}`,
      kind: undefined,
      name: type?.name ?? "No type",
      color: undefined,
      type,
      count: Math.max(count, tickets.length),
      tickets,
    }));
}
