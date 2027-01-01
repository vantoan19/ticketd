import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  client,
  type BrowseTicket,
  type FindFilter,
  type StatusCounts,
  type Ticket,
} from "@/lib/api/client";
import type { TicketTagColor } from "@/lib/api/ticket-tag-groups";
import type { TicketStatus } from "@/lib/statuses";
import {
  skip,
  updatePagedRead,
  updateRead,
  usePagedReads,
  usePrime,
  useRead,
  type Fill,
  type PagedState,
} from "@/lib/workspace-reads";
import { progressSummary } from "./ticket-row";
import {
  PAGE_SIZE,
  boardColumnCardsRead,
  mergeTicketPreservingSummary,
  statusCountsRead,
} from "./ticket-workspace-reads";
import {
  builtInBoardColumns,
  columnById,
  layoutBoardColumns,
  type BoardColumnSource,
  type BoardColumnSpec,
} from "./board-columns";

const EMPTY_TICKETS: BrowseTicket[] = [];
const NO_FRESH: ReadonlySet<string> = new Set();

export type BoardColumn = {
  /** The kind. A column that says nothing more is that built-in status's. */
  status: TicketStatus;
  id?: string;
  name?: string;
  color?: TicketTagColor | undefined;
  hideWhenEmpty?: boolean | undefined;
  unmapped?: boolean | undefined;
  waiting?: boolean | undefined;
  tickets: BrowseTicket[];
  total: number | null;
  hasNextPage: boolean;
  paging: boolean;
  loading: boolean;
  error: string;
  current: boolean;
  failed: boolean;
};

type ColumnWaiter = {
  fromPageCount: number;
  sawFetching: boolean;
  resolve: () => void;
};

type ColumnRead = BoardColumn & {
  id: string;
  name: string;
  skipped: boolean;
  tickets: BrowseTicket[];
  pageCount: number;
  total: number | null;
  hasNextPage: boolean;
  paging: boolean;
  loading: boolean;
  initialSettled: boolean;
  error: string;
  failed: boolean;
  current: boolean;
  signature: string;
  /** Reads toward the extent the column had when it was last shown. */
  hydrate: (() => void) | undefined;
  loadMore: () => Promise<void>;
  retryCards: () => Promise<void>;
};

type PendingPlacement = {
  ticket: BrowseTicket;
  column: string | null;
  at?: number;
  atSignature: string;
};

type CountMove = {
  key: string;
  token: string;
  // A column ID. Null is an Undo from outside the filter. Undefined means the
  // origin is unknown.
  from: string | null | undefined;
  finish: () => void;
  finished: boolean;
};

/** The column the ticket belongs in; null when the filter leaves it out. */
function columnOnBoard(
  source: BoardColumnSource,
  ticket: BrowseTicket,
  filter: FindFilter,
) {
  if (
    ticket.trashed ||
    (filter.status && filter.status !== ticket.status) ||
    (filter.project_statuses?.length &&
      !filter.project_statuses.includes(ticket.project_status?.id ?? "")) ||
    (filter.availability && filter.availability !== ticket.availability)
  )
    return null;
  return source.columnOf(ticket);
}

// Keep the shared count key. Only an overlapping refresh needs to observe
// pending cards. A second move of the same card has a different token.
function createBoardCounts() {
  const pending = new Map<string, string>();
  const read = {
    ...statusCountsRead,
    async call(filter: FindFilter) {
      if (!pending.size) return statusCountsRead.call(filter);
      const moves = [...pending];
      const counts = await client.countTickets(
        filter,
        moves.map(([, id]) => id),
      );
      if (!counts.counted) return counts;
      // The column each pending card was counted in.
      const observed: Record<string, string | null> = {};
      for (const [token, id] of moves) {
        const named = counts.counted_statuses?.[id];
        const hasColumn =
          !counts.layout ||
          counts.layout.waiting?.id === named ||
          counts.layout.columns.some((column) => column.id === named);
        observed[token] =
          (hasColumn ? named : undefined) ?? counts.counted[id] ?? null;
      }
      return { ...counts, counted: observed };
    },
  };
  return { pending, read };
}

const EMPTY_PATCHES: ReadonlyMap<string, PendingPlacement> = new Map();

type FreshTracker = {
  key: string;
  ids: ReadonlySet<string>;
  pageCounts: ReadonlyMap<string, number>;
  settled: boolean;
  lastSignature: string;
  fresh: ReadonlySet<string>;
};

function createFreshTracker(key: string): FreshTracker {
  return {
    key,
    ids: new Set(),
    pageCounts: new Map(),
    settled: false,
    lastSignature: "",
    fresh: NO_FRESH,
  };
}

function advanceFreshTracker(
  current: FreshTracker,
  key: string,
  active: boolean,
  baseSignature: string,
  columns: readonly ColumnRead[],
): FreshTracker {
  if (current.key !== key) {
    const reset = createFreshTracker(key);
    return advanceFreshTracker(reset, key, active, baseSignature, columns);
  }
  if (!active) return current;

  if (!current.settled) {
    if (!columns.every((col) => col.initialSettled)) return current;
    const ids = new Set<string>(current.ids);
    for (const col of columns) {
      for (const item of col.tickets) ids.add(item.id);
    }
    return {
      key,
      ids,
      pageCounts: new Map(columns.map((col) => [col.id, col.pageCount])),
      settled: true,
      lastSignature: baseSignature,
      fresh: NO_FRESH,
    };
  }

  if (current.lastSignature === baseSignature) return current;

  const ids = new Set<string>(current.ids);
  const arrived = new Set<string>();
  const pageCounts = new Map<string, number>();
  for (const col of columns) {
    const grewByPaging = col.pageCount > (current.pageCounts.get(col.id) ?? 0);
    for (const item of col.tickets) {
      if (!ids.has(item.id)) {
        if (!grewByPaging && !col.loading) arrived.add(item.id);
        ids.add(item.id);
      }
    }
    pageCounts.set(col.id, col.pageCount);
  }

  return {
    key,
    ids,
    pageCounts,
    settled: true,
    lastSignature: baseSignature,
    fresh: arrived.size > 0 ? arrived : current.fresh,
  };
}

/** The core's immutable local number orders a column, independent of device references. */
function slotOf(
  column: readonly BrowseTicket[],
  ticket: BrowseTicket,
  sorted: boolean,
) {
  // A chosen order is the core's to give: first, until the column is read again.
  if (sorted) return 0;
  const number = ticket.local_number;
  // Older saved outcomes carry no order. Do not infer it from their references.
  if (number == null || column.some((item) => item.local_number == null))
    return 0;
  const older = column.findIndex(
    (item) => item.local_number != null && item.local_number < number,
  );
  return older < 0 ? column.length : older;
}

const noopAsync = async () => {};

type BoardCountsState = ReturnType<typeof useRead<FindFilter, StatusCounts>>;

/** Intersect, rather than replace, an explicit status constraint. */
function skips(column: BoardColumnSpec, filter: FindFilter) {
  return Boolean(
    (filter.status && filter.status !== column.kind) ||
    (filter.project_statuses?.length &&
      column.id !== column.kind &&
      !filter.project_statuses.includes(column.id)),
  );
}

function columnArgs(
  source: BoardColumnSource,
  column: BoardColumnSpec,
  board: FindFilter,
) {
  return { name: column.name, filter: source.filterFor(column, board), board };
}

/** Every column's read: its pages, its count, its failure and its retry. */
function useBoardColumnReads(
  source: BoardColumnSource,
  filter: FindFilter,
  countsState: BoardCountsState,
  active: boolean,
  desiredLimits?: () => Record<string, number> | undefined,
): ColumnRead[] {
  const skipsColumn = (column: BoardColumnSpec) =>
    skips(column, filter) ||
    ((column.unmapped === true || column.waiting === true) &&
      !countsState.failure &&
      (!countsState.value || source.total(countsState.value, column) === 0));
  const cards = usePagedReads(
    boardColumnCardsRead,
    source.columns.map(
      (column) =>
        [
          column.id,
          skipsColumn(column) ? skip : columnArgs(source, column, filter),
        ] as const,
    ),
    { active, keepPreviousData: true },
  );

  const waitersRef = useRef(new Map<string, ColumnWaiter[]>());
  useEffect(() => {
    for (const [id, waiters] of waitersRef.current) {
      const index = source.columns.findIndex((column) => column.id === id);
      const column = source.columns[index];
      const state = cards[index];
      const remaining: ColumnWaiter[] = [];
      for (const waiter of waiters) {
        if (state?.loadingMore) {
          waiter.sawFetching = true;
          remaining.push(waiter);
          continue;
        }
        const done =
          !column ||
          !state ||
          skipsColumn(column) ||
          !active ||
          state.failure !== null ||
          !state.more ||
          (state.value?.pageCount ?? 0) > waiter.fromPageCount ||
          waiter.sawFetching;
        if (done) waiter.resolve();
        else remaining.push(waiter);
      }
      if (remaining.length) waitersRef.current.set(id, remaining);
      else waitersRef.current.delete(id);
    }
  });

  // Flush any pending loadMore waiters if the Board unmounts.
  useEffect(() => {
    const waiting = waitersRef.current;
    return () => {
      for (const waiters of waiting.values())
        for (const waiter of waiters) waiter.resolve();
      waiting.clear();
    };
  }, []);

  const loadMore = (id: string, state: PagedState<{ pageCount: number }>) => {
    if (
      !active ||
      state.loadingMore ||
      state.status !== "ready" ||
      !state.more ||
      state.failure !== null
    )
      return Promise.resolve();
    return new Promise<void>((resolve) => {
      waitersRef.current.set(id, [
        ...(waitersRef.current.get(id) ?? []),
        {
          fromPageCount: state.value?.pageCount ?? 0,
          sawFetching: false,
          resolve,
        },
      ]);
      state.showMore();
    });
  };

  const columns = source.columns.map((column, index) => {
    const state = cards[index]!;
    const read = readColumn(
      column,
      state,
      skipsColumn(column),
      countsState.value ? source.total(countsState.value, column) : null,
      active,
      desiredLimits?.()?.[column.id] ?? 0,
    );
    // A skipped column has no next page, so this does nothing there.
    return { ...read, loadMore: () => loadMore(column.id, state) };
  });
  useEffect(() => {
    for (const column of columns) column.hydrate?.();
  });
  return columns;
}

function readColumn(
  column: BoardColumnSpec,
  cardsState: PagedState<{ tickets: BrowseTicket[]; pageCount: number }>,
  skipped: boolean,
  countTotal: number | null,
  active: boolean,
  desiredLimit: number,
): Omit<ColumnRead, "loadMore"> {
  const spec = {
    id: column.id,
    status: column.kind,
    name: column.name,
    color: column.color,
    hideWhenEmpty: column.hideWhenEmpty,
    unmapped: column.unmapped,
    waiting: column.waiting,
  };
  const loadedTickets = cardsState.value?.tickets ?? EMPTY_TICKETS;
  const pageCount = cardsState.value?.pageCount ?? 0;
  const hydratingLimit =
    !skipped &&
    active &&
    desiredLimit > 0 &&
    cardsState.value !== undefined &&
    loadedTickets.length < desiredLimit &&
    cardsState.more &&
    cardsState.failure === null;

  if (skipped) {
    return {
      ...spec,
      skipped: true,
      tickets: EMPTY_TICKETS,
      pageCount: 0,
      total: 0,
      hasNextPage: false,
      paging: false,
      loading: false,
      initialSettled: true,
      error: "",
      failed: false,
      current: true,
      signature: "skipped",
      hydrate: undefined,
      retryCards: noopAsync,
    };
  }

  const failure = cardsState.failure;
  const incompleteLimit =
    desiredLimit > 0 &&
    loadedTickets.length < desiredLimit &&
    (hydratingLimit || cardsState.failedMore);
  const loading =
    active &&
    !failure &&
    (cardsState.loadingMore ||
      cardsState.status === "loading" ||
      hydratingLimit);
  const total =
    incompleteLimit || cardsState.value === undefined ? null : countTotal;
  const signature = `${pageCount}:${total ?? "x"}:${loadedTickets
    .map(
      (item) =>
        `${item.id}@${item.status}:${item.title}:${item.updated_at ?? ""}:${progressSummary(item)?.activity_id ?? ""}`,
    )
    .join(",")}`;

  return {
    ...spec,
    skipped: false,
    tickets: loadedTickets,
    pageCount,
    total,
    hasNextPage:
      cardsState.more &&
      (cardsState.failure === null || cardsState.loadingMore),
    paging: cardsState.loadingMore,
    loading,
    initialSettled:
      (cardsState.status === "ready" &&
        !hydratingLimit &&
        !cardsState.loadingMore) ||
      failure !== null,
    error: failure ? failure.sentence : "",
    failed: failure !== null,
    current: cardsState.value !== undefined && cardsState.current,
    signature,
    hydrate:
      hydratingLimit && cardsState.status === "ready" && !cardsState.loadingMore
        ? cardsState.showMore
        : undefined,
    retryCards: cardsState.retry,
  };
}

function sameBoardColumn(a: BoardColumn, b: BoardColumn): boolean {
  return (
    a.id === b.id &&
    a.status === b.status &&
    a.name === b.name &&
    a.color === b.color &&
    a.hideWhenEmpty === b.hideWhenEmpty &&
    a.unmapped === b.unmapped &&
    a.waiting === b.waiting &&
    a.total === b.total &&
    a.hasNextPage === b.hasNextPage &&
    a.paging === b.paging &&
    a.loading === b.loading &&
    a.error === b.error &&
    a.current === b.current &&
    a.failed === b.failed &&
    (a.tickets === b.tickets ||
      (a.tickets.length === b.tickets.length &&
        a.tickets.every((item, index) => item === b.tickets[index])))
  );
}

/** A read column as the Board shows it. */
function shownColumn(column: ColumnRead): BoardColumn {
  return {
    id: column.id,
    status: column.status,
    name: column.name,
    color: column.color,
    hideWhenEmpty: column.hideWhenEmpty,
    unmapped: column.unmapped,
    waiting: column.waiting,
    tickets: column.tickets,
    total: column.total,
    hasNextPage: column.hasNextPage,
    paging: column.paging,
    loading: column.loading,
    error: column.error,
    current: column.current,
    failed: column.failed,
  };
}

function applyColumnPatches(
  baseColumns: readonly ColumnRead[],
  patches: ReadonlyMap<string, PendingPlacement>,
  baseSignature: string,
  sorted: boolean,
): BoardColumn[] {
  const allSettled = baseColumns.every((column) => !column.loading);
  const activePatches = new Map<string, PendingPlacement>();
  for (const [id, patch] of patches) {
    if (allSettled && patch.atSignature !== baseSignature) {
      const presentInOtherColumn = baseColumns.some(
        (col) =>
          col.id !== patch.column && col.tickets.some((item) => item.id === id),
      );
      const matchesTarget = Boolean(
        baseColumns
          .find((col) => col.id === patch.column)
          ?.tickets.some((item) => item.id === id),
      );
      if (matchesTarget && !presentInOtherColumn) continue;
    }
    activePatches.set(id, patch);
  }

  if (activePatches.size === 0) return baseColumns.map(shownColumn);

  const result = baseColumns.map((column) => ({
    ...shownColumn(column),
    tickets: column.tickets.filter((item) => !activePatches.has(item.id)),
  }));

  for (const patch of activePatches.values()) {
    const target = result.find((column) => column.id === patch.column);
    if (!target) continue;
    const slot = patch.at ?? slotOf(target.tickets, patch.ticket, sorted);
    target.tickets = [
      ...target.tickets.slice(0, slot),
      patch.ticket,
      ...target.tickets.slice(slot),
    ];
  }

  return result;
}

/**
 * Card pages are independent per column. One status-count read supplies all
 * column totals, with the same filter as the Board.
 */
export function useTicketBoard(
  filter: FindFilter,
  active: boolean,
  desiredLimits?: () => Record<string, number> | undefined,
  viewSource: BoardColumnSource = builtInBoardColumns,
  useCountLayout = false,
) {
  // List pagination is deliberately absent: each column owns its own extent.
  const key = JSON.stringify({ ...filter, offset: 0, limit: PAGE_SIZE });
  const requestFilter = useMemo<FindFilter>(
    () => JSON.parse(key) as FindFilter,
    [key],
  );

  const [boardCounts] = useState(createBoardCounts);
  const countsState = useRead(boardCounts.read, requestFilter, {
    active,
    keepPreviousData: !useCountLayout,
  });
  const countLayout = active ? countsState.value?.layout : undefined;
  const source = useMemo(
    () => (countLayout ? layoutBoardColumns(countLayout) : viewSource),
    [countLayout, viewSource],
  );
  const retryCounts = countsState.retry;

  const rawColumns = useBoardColumnReads(
    source,
    requestFilter,
    countsState,
    active,
    desiredLimits,
  );

  const prime = usePrime();
  const [patchState, setPatchState] = useState<{
    key: string;
    byId: ReadonlyMap<string, PendingPlacement>;
  }>({ key, byId: EMPTY_PATCHES });
  const patchGeneration = useRef(0);
  const patches = useMemo(
    () => (patchState.key === key ? patchState.byId : EMPTY_PATCHES),
    [patchState, key],
  );

  const baseSignature = rawColumns.map((column) => column.signature).join("|");

  const [freshTracker, setFreshTracker] = useState<FreshTracker>(() =>
    createFreshTracker(key),
  );
  const advancedTracker = advanceFreshTracker(
    freshTracker,
    key,
    active,
    baseSignature,
    rawColumns,
  );
  if (advancedTracker !== freshTracker) setFreshTracker(advancedTracker);

  const nextDisplayed = applyColumnPatches(
    rawColumns,
    patches,
    baseSignature,
    Boolean(requestFilter.sort),
  );
  // Keep unchanged column objects and the outer array referentially stable across renders.
  const [stableDisplayed, setStableDisplayed] =
    useState<BoardColumn[]>(nextDisplayed);
  let displayed = stableDisplayed;
  const stabilized = nextDisplayed.map((column, index) => {
    const prev = stableDisplayed[index];
    return prev && sameBoardColumn(prev, column) ? prev : column;
  });
  const displayedChanged =
    stabilized.length !== stableDisplayed.length ||
    stabilized.some((column, index) => column !== stableDisplayed[index]);
  if (displayedChanged) {
    displayed = stabilized;
    setStableDisplayed(stabilized);
  }

  const latestRef = useRef({
    rawColumns,
    displayed,
    baseSignature,
    patches,
  });
  useLayoutEffect(() => {
    latestRef.current = {
      rawColumns,
      displayed,
      baseSignature,
      patches,
    };
  }, [rawColumns, displayed, baseSignature, patches]);

  const beginMove = useCallback(
    (ticket: BrowseTicket): CountMove => {
      const token = crypto.randomUUID();
      boardCounts.pending.set(token, ticket.id);
      const from =
        columnOnBoard(source, ticket, requestFilter) === null
          ? null
          : latestRef.current.rawColumns.find(
              (column) =>
                !column.skipped &&
                column.id === source.columnOf(ticket) &&
                column.tickets.some((item) => item.id === ticket.id),
            )?.id;
      const move = {
        key,
        token,
        from,
        finished: false,
        finish() {
          move.finished = true;
          boardCounts.pending.delete(token);
        },
      };
      return move;
    },
    [boardCounts, key, requestFilter, source],
  );

  const refresh = useCallback(async () => {
    if (!active) return;
    const genAtStart = patchGeneration.current;
    setFreshTracker((current) => ({ ...current, fresh: NO_FRESH }));
    await Promise.all([
      retryCounts(),
      ...latestRef.current.rawColumns.map((column) => column.retryCards()),
    ]);
    if (patchGeneration.current === genAtStart) {
      setPatchState((current) =>
        current.key === key && current.byId.size > 0
          ? { key, byId: EMPTY_PATCHES }
          : current,
      );
    }
  }, [active, key, retryCounts, setFreshTracker]);

  const retryFailed = useCallback(async () => {
    if (!active) return;
    const failedColumns = latestRef.current.rawColumns.filter(
      (column) => column.failed,
    );
    if (failedColumns.length === 0 && !countsState.failure) {
      await refresh();
      return;
    }
    await Promise.all([
      ...(countsState.failure ? [retryCounts()] : []),
      ...failedColumns.map((column) => column.retryCards()),
    ]);
  }, [active, countsState.failure, refresh, retryCounts]);

  const loadMore = useCallback(async (id: string) => {
    const column = latestRef.current.rawColumns.find((item) => item.id === id);
    if (!column) return;
    await column.loadMore();
  }, []);

  const matches = useCallback(
    async (ticket: Ticket): Promise<boolean> => {
      if (!columnOnBoard(source, ticket, requestFilter)) return false;
      // Ask the core with the same filters. A newly moved card can be beyond the loaded prefix.
      for (let offset = 0; ; offset += PAGE_SIZE) {
        const page = await client.findTicketRows({
          ...requestFilter,
          status: ticket.status,
          offset,
          limit: PAGE_SIZE,
        });
        if (page.some((item) => item.reference === ticket.reference))
          return true;
        if (page.length < PAGE_SIZE) return false;
      }
    },
    [requestFilter, source],
  );

  const confirmTicket = useCallback(
    (ticket: Ticket, move?: CountMove) => {
      patchGeneration.current += 1;
      setFreshTracker((current) => {
        const ids = new Set(current.ids);
        ids.add(ticket.id);
        return { ...current, ids, fresh: NO_FRESH };
      });
      const target = columnOnBoard(source, ticket, requestFilter);
      const existingAt = latestRef.current.patches.get(ticket.id)?.at;
      const columns = latestRef.current.rawColumns;
      const wasOnBoard =
        (move?.key === key && move.from !== undefined) ||
        columns.some(
          (column) =>
            !column.skipped &&
            column.tickets.some((item) => item.id === ticket.id),
        );
      const fills: Fill[] = [];

      for (const col of columns) {
        if (col.skipped) continue;
        const colArgs = columnArgs(
          source,
          columnById(source, col.id),
          requestFilter,
        );
        const inCol = col.tickets.some((item) => item.id === ticket.id);
        if (col.id !== target) {
          if (!inCol) continue;
          fills.push(
            updatePagedRead(boardColumnCardsRead, colArgs, (page) => {
              const rows = page.rows.filter((item) => item.id !== ticket.id);
              return rows.length === page.rows.length
                ? page
                : { ...page, rows };
            }),
          );
        } else if (inCol) {
          fills.push(
            updatePagedRead(boardColumnCardsRead, colArgs, (page) => {
              let changed = false;
              const rows = page.rows.map((item) => {
                if (item.id !== ticket.id) return item;
                changed = true;
                return mergeTicketPreservingSummary(item, ticket);
              });
              return changed ? { ...page, rows } : page;
            }),
          );
        } else if (wasOnBoard) {
          const insertAt =
            existingAt ??
            slotOf(col.tickets, ticket, Boolean(requestFilter.sort));
          let remaining = insertAt;
          let inserted = false;
          fills.push(
            updatePagedRead(boardColumnCardsRead, colArgs, (page) => {
              if (inserted) return page;
              if (remaining <= page.rows.length || page.nextOffset === null) {
                const index = Math.min(remaining, page.rows.length);
                inserted = true;
                return {
                  ...page,
                  rows: [
                    ...page.rows.slice(0, index),
                    ticket,
                    ...page.rows.slice(index),
                  ],
                };
              }
              remaining -= page.rows.length;
              return page;
            }),
          );
        }
      }
      if (
        move &&
        !move.finished &&
        move.key === key &&
        move.from !== undefined
      ) {
        const origin = move.from;
        fills.push(
          updateRead(statusCountsRead, requestFilter, (counts) => {
            // A read begun before this move still counts the origin. A later
            // snapshot tells us exactly where (or whether) it counted the card.
            const observed = counts.counted?.[move.token];
            const from = observed === undefined ? origin : observed;
            return from === target
              ? counts
              : source.recount(counts, from, target);
          }),
        );
      }
      move?.finish();
      if (fills.length > 0) prime({ fills });
      setPatchState((current) => {
        if (current.key !== key || !current.byId.has(ticket.id)) return current;
        const next = new Map(current.byId);
        next.delete(ticket.id);
        return { key, byId: next };
      });
    },
    [key, prime, requestFilter, source, setFreshTracker],
  );

  const placeTicket = useCallback(
    /** Shows the ticket in its column; answers where it was (a column ID). */
    (ticket: BrowseTicket, at?: number): { status: string; index: number } => {
      let from = { status: "", index: -1 };
      for (const column of latestRef.current.displayed) {
        const index = column.tickets.findIndex((item) => item.id === ticket.id);
        if (index >= 0) {
          from = { status: column.id ?? column.status, index };
          break;
        }
      }
      patchGeneration.current += 1;
      setFreshTracker((current) => {
        const ids = new Set(current.ids);
        ids.add(ticket.id);
        return { ...current, ids, fresh: NO_FRESH };
      });
      const atSignature = latestRef.current.baseSignature;
      setPatchState((current) => {
        const base =
          current.key === key
            ? new Map(current.byId)
            : new Map<string, PendingPlacement>();
        base.set(ticket.id, {
          ticket,
          column: columnOnBoard(source, ticket, requestFilter),
          ...(at !== undefined && { at }),
          atSignature,
        });
        return { key, byId: base };
      });
      return from;
    },
    [key, requestFilter, source, setFreshTracker],
  );

  return {
    /** Absent only on a stand-in Board, which has the built-in columns. */
    source: source as BoardColumnSource | undefined,
    columns: displayed,
    countsFailed: countsState.failure !== null,
    countsCurrent: countsState.current,
    /** Ids of tickets the last refresh added to a board already showing. */
    fresh: advancedTracker.key === key ? advancedTracker.fresh : NO_FRESH,
    refresh,
    retryFailed,
    loadMore,
    matches,
    confirmTicket,
    beginMove,
    placeTicket,
    key,
  };
}
