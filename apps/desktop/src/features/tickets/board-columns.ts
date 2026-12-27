import type { BrowseTicket, FindFilter, StatusCounts } from "@/lib/api/client";
import type { TicketTagColor } from "@/lib/api/ticket-tag-groups";
import {
  statusCountKey,
  ticketStatuses,
  type TicketStatus,
} from "@/lib/statuses";

export type BoardColumnSpec = {
  /** A built-in column's id is its kind's name, so saved places keep working. */
  id: string;
  /** Decides the glyph and every rule that follows from a status. */
  kind: TicketStatus;
  name: string;
  color?: TicketTagColor;
};

/**
 * Where the Board's columns come from, and which tickets are in each. A
 * Project's own statuses are another one of these.
 */
export type BoardColumnSource = {
  /** In display order. */
  columns: readonly BoardColumnSpec[];
  columnOf(ticket: BrowseTicket): string;
  /** The ticket as it will read once moved, to show the move at once. */
  move(ticket: BrowseTicket, column: BoardColumnSpec): BrowseTicket;
  /** The filter that reads the column's cards, inside the Board's. */
  filterFor(column: BoardColumnSpec, filter: FindFilter): FindFilter;
  total(counts: StatusCounts, column: BoardColumnSpec): number;
  /**
   * The counts with one ticket moved between two columns (null: outside the
   * filter); the same counts when they don't hold it.
   */
  recount(
    counts: StatusCounts,
    from: string | null,
    to: string | null,
  ): StatusCounts;
};

const countKey = (id: string) => statusCountKey[id as TicketStatus];

/** One column for each status. */
export const builtInBoardColumns: BoardColumnSource = {
  columns: ticketStatuses.map((status) => ({
    id: status,
    kind: status,
    name: status,
  })),
  columnOf: (ticket) => ticket.status,
  move: (ticket, column) => ({ ...ticket, status: column.kind }),
  filterFor: (column, filter) => ({ ...filter, status: column.kind }),
  total: (counts, column) => counts[countKey(column.id)],
  recount(counts, from, to) {
    const next = { ...counts };
    if (from) {
      if (!next[countKey(from)]) return counts;
      next[countKey(from)]--;
      next.total--;
    }
    if (to) {
      next[countKey(to)]++;
      next.total++;
    }
    return next;
  },
};

/** The column with this id; an id that names none reads as a built-in status. */
export function columnById(
  source: BoardColumnSource,
  id: string,
): BoardColumnSpec {
  return (
    source.columns.find((column) => column.id === id) ?? {
      id,
      kind: id as TicketStatus,
      name: id,
    }
  );
}

/**
 * A read column as a spec. One that says only its status is that built-in
 * status's column.
 */
export function columnSpec(column: {
  status: TicketStatus;
  id?: string;
  name?: string;
  color?: TicketTagColor | undefined;
}): BoardColumnSpec {
  return {
    id: column.id ?? column.status,
    kind: column.status,
    name: column.name ?? column.status,
    ...(column.color && { color: column.color }),
  };
}
