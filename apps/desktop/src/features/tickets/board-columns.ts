import { NEEDS_INFO_STATUS_ID } from "@/lib/api/workflow-contract";
import type {
  BoardStatusLayout,
  BrowseTicket,
  FindFilter,
  Project,
  ProjectStatusColumn,
  StatusCounts,
} from "@/lib/api/client";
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
  /** A kind without a status of the Project: shown only while it has tickets. */
  hideWhenEmpty?: boolean;
  /** Other statuses of a kind that already has named columns in this view. */
  unmapped?: boolean;
  /** Only an outcome can put a ticket here. */
  waiting?: boolean;
  /** A filter on the same name in several workflows. */
  matchingIds?: readonly string[];
};

/**
 * Where the Board's columns come from, and which tickets are in each. A
 * Project's own statuses are another one of these.
 */
export type BoardColumnSource = {
  /** In display order. */
  columns: readonly BoardColumnSpec[];
  namedWorkflow?: boolean;
  filterStatuses?: readonly BoardColumnSpec[];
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
  /**
   * On a Project's own columns: where naming only a kind lands. Absent when
   * the columns are the kinds.
   */
  defaultColumn?(kind: TicketStatus): string;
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
  move(ticket, column) {
    const moved = { ...ticket, status: column.kind };
    // A Project's status belongs to the kind the ticket leaves.
    if (ticket.status !== column.kind) delete moved.project_status;
    return moved;
  },
  filterFor(column, filter) {
    return filter.project_statuses?.length
      ? { ...filter, board_kind: column.kind }
      : { ...filter, status: column.kind };
  },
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

/**
 * A ticket's named choices in order. A kind without a named status is offered
 * only while the ticket has it (`kind`).
 */
export function statusChoices(
  statuses: readonly ProjectStatusColumn[] | undefined,
  kind?: string,
): readonly BoardColumnSpec[] {
  if (!statuses?.length) return builtInBoardColumns.columns;
  return projectBoardColumns(statuses).columns.filter(
    (column) => !column.hideWhenEmpty || column.id === kind,
  );
}

export function statusColumnsFor(
  projectId: string | null,
  projects: readonly Project[],
  workspaceStatuses: readonly ProjectStatusColumn[] | undefined,
) {
  if (projectId === null) return workspaceStatuses;
  const project = projects.find(({ id }) => id === projectId);
  if (project?.status_source === "workspace") return workspaceStatuses;
  return project?.status_source === "built_in" ? undefined : project?.statuses;
}

/** A drop is available when the ticket can actually land in that column. */
export function canDropInStatusColumn(
  ticket: BrowseTicket,
  column: BoardColumnSpec,
  projects: readonly Project[],
  workspaceStatuses: readonly ProjectStatusColumn[],
  namedWorkflow = false,
) {
  if (column.waiting) return false;
  if (ticket.project_status?.id === NEEDS_INFO_STATUS_ID)
    return column.kind === "Canceled" || column.kind === "Duplicate";
  if (namedWorkflow) return true;
  if (column.id === column.kind && !column.unmapped) return true;
  const available = statusColumnsFor(
    ticket.project_id,
    projects,
    workspaceStatuses,
  );
  if (column.unmapped)
    return !available?.some(
      ({ id, kind }) =>
        kind === column.kind &&
        workspaceStatuses.some((status) => status.id === id),
    );
  return available?.some(({ id }) => column.id === id) === true;
}

/** The Project status a choice names; a built-in one names only its kind. */
export function namedStatus(choice: BoardColumnSpec) {
  return choice.id === choice.kind
    ? undefined
    : { id: choice.id, name: choice.name, color: choice.color as string };
}

/** The column with this id; an id that names none reads as a built-in status. */
export function columnById(
  source: BoardColumnSource,
  id: string,
): BoardColumnSpec {
  if (id.startsWith(STATUS_NAME_FILTER)) {
    const key = id.slice(STATUS_NAME_FILTER.length);
    const matching = (source.filterStatuses ?? source.columns).filter(
      (column) =>
        column.id !== column.kind &&
        !column.waiting &&
        column.name.toLowerCase() === key,
    );
    const [first] = matching;
    if (first)
      return { ...first, id, matchingIds: matching.map((column) => column.id) };
  }
  return (
    source.columns.find((column) => column.id === id) ??
    source.filterStatuses?.find((column) => column.id === id) ?? {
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
  unmapped?: boolean | undefined;
  waiting?: boolean | undefined;
}): BoardColumnSpec {
  return {
    id: column.id ?? column.status,
    kind: column.status,
    name: column.name ?? column.status,
    ...(column.color && { color: column.color }),
    ...(column.unmapped && { unmapped: true }),
    ...(column.waiting && { waiting: true }),
  };
}

/**
 * A Project's own statuses in its order. A kind with none of them keeps its
 * built-in column: before Done while it has tickets, and Canceled and Duplicate
 * at the end as always.
 */
export function projectBoardColumns(
  statuses: readonly ProjectStatusColumn[],
  showUnmapped = false,
): BoardColumnSource {
  const own = new Map(statuses.map((status) => [status.id, status]));
  const columns: BoardColumnSpec[] = statuses.map(
    ({ id, kind, name, color }) => ({ id, kind, name, color }),
  );
  const missing = (kind: TicketStatus) =>
    !statuses.some((status) => status.kind === kind);
  const builtIn = (kind: TicketStatus) => ({ id: kind, kind, name: kind });
  const fallback = (kind: TicketStatus) => ({
    ...builtIn(kind),
    ...(showUnmapped &&
      !missing(kind) && {
        hideWhenEmpty: true,
        unmapped: true,
      }),
  });
  const done = columns.findIndex((column) => column.kind === "Done");
  columns.splice(
    done < 0 ? columns.length : done,
    0,
    ...(["Todo", "In progress", "In review"] as const)
      .filter((kind) => showUnmapped || missing(kind))
      .map((kind) => ({ ...fallback(kind), hideWhenEmpty: true })),
  );
  columns.push(
    ...(["Done", "Canceled", "Duplicate"] as const)
      .filter((kind) => showUnmapped || missing(kind))
      .map(fallback),
  );
  const total = (counts: StatusCounts, id: string) =>
    own.has(id)
      ? (counts.project_statuses?.[id] ?? 0)
      : ((showUnmapped
          ? counts.unmapped_statuses?.[countKey(id)]
          : undefined) ??
        (missing(id as TicketStatus) ? counts[countKey(id)] : 0));
  return {
    columns,
    columnOf: (ticket) => {
      const id = ticket.project_status?.id;
      return id && own.has(id) ? id : ticket.status;
    },
    move(ticket, column) {
      const rest = { ...ticket };
      delete rest.project_status;
      const status = own.get(column.id);
      return {
        ...rest,
        status: column.kind,
        ...(status && {
          project_status: {
            id: status.id,
            name: status.name,
            color: status.color,
          },
        }),
      };
    },
    filterFor: (column, filter) =>
      own.has(column.id)
        ? { ...filter, status: null, project_statuses: [column.id] }
        : {
            ...filter,
            status: column.kind,
            ...(column.unmapped && { board_unmapped_status: true }),
          },
    total: (counts, column) => total(counts, column.id),
    recount(counts, from, to) {
      if (from && !total(counts, from)) return counts;
      const next = {
        ...counts,
        project_statuses: { ...counts.project_statuses },
        ...(counts.unmapped_statuses && {
          unmapped_statuses: { ...counts.unmapped_statuses },
        }),
      };
      for (const [id, by] of [
        [from, -1],
        [to, 1],
      ] as const) {
        if (!id) continue;
        if (own.has(id))
          next.project_statuses[id] = (next.project_statuses[id] ?? 0) + by;
        else if (showUnmapped && next.unmapped_statuses)
          next.unmapped_statuses[countKey(id)] += by;
        else next[countKey(id)] += by;
        next.total += by;
      }
      return next;
    },
    defaultColumn: (kind) =>
      statuses.find((status) => status.kind === kind && status.default)?.id ??
      kind,
  };
}

export const STATUS_NAME_FILTER = "status-name:";

export function statusFilterOptions(
  source: BoardColumnSource,
): readonly BoardColumnSpec[] {
  if (!source.filterStatuses?.length) return source.columns;
  const byName = new Map<string, BoardColumnSpec[]>();
  for (const column of source.filterStatuses) {
    const key = column.name.toLowerCase();
    const group = byName.get(key);
    if (group) group.push(column);
    else byName.set(key, [column]);
  }
  const named = [...byName.entries()].flatMap(([key, group]) => {
    const [first] = group;
    if (!first) return [];
    return [
      {
        ...first,
        ...(group.length > 1 && {
          id: STATUS_NAME_FILTER + key,
          matchingIds: group.map((column) => column.id),
        }),
      },
    ];
  });
  return [...source.columns, ...named];
}

export function layoutBoardColumns(
  layout: BoardStatusLayout,
): BoardColumnSource {
  const base =
    layout.scope === "kinds" || layout.columns.length === 0
      ? builtInBoardColumns
      : projectBoardColumns(layout.columns, layout.scope === "workspace");
  const { waiting } = layout;
  const source = {
    ...base,
    ...(layout.scope === "workflow" && { namedWorkflow: true }),
    ...(layout.filter_statuses && { filterStatuses: layout.filter_statuses }),
  };
  if (!waiting) return source;

  const lane = { ...waiting, waiting: true, hideWhenEmpty: true };
  const columns = [...source.columns];
  const before = source.defaultColumn
    ? columns.findIndex(({ kind }) => kind === "Done")
    : columns.findIndex(({ kind }) => kind === "Todo") + 1;
  columns.splice(before < 0 ? columns.length : before, 0, lane);
  const count = (counts: StatusCounts) =>
    counts.project_statuses?.[waiting.id] ?? 0;
  return {
    ...source,
    columns,
    columnOf: (ticket) =>
      ticket.project_status?.id === waiting.id
        ? waiting.id
        : source.columnOf(ticket),
    move(ticket, column) {
      // A kind change out of the waiting lane leaves its reserved identity behind.
      const moved = source.move(ticket, column);
      if (moved.project_status?.id === waiting.id && column.id !== waiting.id)
        delete moved.project_status;
      return moved;
    },
    filterFor(column, filter) {
      if (column.waiting)
        return { ...filter, status: null, project_statuses: [waiting.id] };
      const criteria = source.filterFor(column, filter);
      return column.id === column.kind && column.kind === waiting.kind
        ? { ...criteria, board_kind: column.kind }
        : criteria;
    },
    total(counts, column) {
      if (column.waiting) return count(counts);
      const total = source.total(counts, column);
      const ordinaryTodo =
        column.id === column.kind && column.kind === waiting.kind;
      const separated =
        source.defaultColumn &&
        layout.scope === "workspace" &&
        counts.unmapped_statuses;
      return ordinaryTodo && !separated
        ? Math.max(0, total - count(counts))
        : total;
    },
    recount(counts, from, to) {
      const change = Number(to === waiting.id) - Number(from === waiting.id);
      const next = source.recount(
        counts,
        from === waiting.id ? null : from,
        to === waiting.id ? null : to,
      );
      if (!change) return next;
      return {
        ...next,
        todo: next.todo + change,
        total: next.total + change,
        project_statuses: {
          ...next.project_statuses,
          [waiting.id]: count(counts) + change,
        },
      };
    },
  };
}
