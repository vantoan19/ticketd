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
import {
  statusCountKey,
  ticketStatuses,
  type TicketStatus,
} from "@/lib/statuses";
import {
  skip,
  updatePagedRead,
  updateRead,
  usePagedRead,
  usePrime,
  useRead,
  type Fill,
} from "@/lib/workspace-reads";
import { progressSummary } from "./ticket-row";
import {
  PAGE_SIZE,
  boardColumnCardsRead,
  mergeTicketPreservingSummary,
  statusCountsRead,
} from "./ticket-workspace-reads";

const EMPTY_TICKETS: BrowseTicket[] = [];
const NO_FRESH: ReadonlySet<string> = new Set();

export type BoardColumn = {
  status: TicketStatus;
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

type ColumnHookResult = {
  status: TicketStatus;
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
  loadMore: () => Promise<void>;
  retryCards: () => Promise<void>;
};

type PendingPlacement = {
  ticket: BrowseTicket;
  status: TicketStatus | null;
  at?: number;
  atSignature: string;
};

type CountMove = {
  key: string;
  token: string;
  // Null is an Undo from outside the filter. Undefined means the origin is unknown.
  from: TicketStatus | null | undefined;
  finish: () => void;
  finished: boolean;
};

function boardStatus(ticket: BrowseTicket, filter: FindFilter) {
  if (
    ticket.trashed ||
    (filter.status && filter.status !== ticket.status) ||
    (filter.availability && filter.availability !== ticket.availability)
  )
    return null;
  return ticket.status as TicketStatus;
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
      const observed: Record<string, TicketStatus | null> = {};
      for (const [token, id] of moves)
        observed[token] = counts.counted[id] ?? null;
      return { ...counts, counted: observed };
    },
  };
  return { pending, read };
}

const EMPTY_PATCHES: ReadonlyMap<string, PendingPlacement> = new Map();

type FreshTracker = {
  key: string;
  ids: ReadonlySet<string>;
  pageCounts: readonly number[];
  settled: boolean;
  lastSignature: string;
  fresh: ReadonlySet<string>;
};

function createFreshTracker(key: string): FreshTracker {
  return {
    key,
    ids: new Set(),
    pageCounts: ticketStatuses.map(() => 0),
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
  columns: readonly ColumnHookResult[],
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
      pageCounts: columns.map((col) => col.pageCount),
      settled: true,
      lastSignature: baseSignature,
      fresh: NO_FRESH,
    };
  }

  if (current.lastSignature === baseSignature) return current;

  const ids = new Set<string>(current.ids);
  const arrived = new Set<string>();
  const pageCounts = columns.map((col, index) => {
    const previousPages = current.pageCounts[index] ?? 0;
    const grewByPaging = col.pageCount > previousPages;
    for (const item of col.tickets) {
      if (!ids.has(item.id)) {
        if (!grewByPaging && !col.loading) arrived.add(item.id);
        ids.add(item.id);
      }
    }
    return col.pageCount;
  });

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
function slotOf(column: readonly BrowseTicket[], ticket: BrowseTicket) {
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

function useBoardColumnRead(
  status: TicketStatus,
  filter: FindFilter,
  countsState: BoardCountsState,
  active: boolean,
  desiredLimits?: () => Record<string, number> | undefined,
): ColumnHookResult {
  // Intersect, rather than replace, an explicit status constraint.
  const skipped = Boolean(filter.status && filter.status !== status);
  const args = useMemo(
    () => (skipped ? skip : { status, filter }),
    [skipped, status, filter],
  );
  const cardsState = usePagedRead(boardColumnCardsRead, args, {
    active,
    keepPreviousData: true,
  });
  const loadedTickets = cardsState.value?.tickets ?? EMPTY_TICKETS;
  const pageCount = cardsState.value?.pageCount ?? 0;
  const countTotal = countsState.value?.[statusCountKey[status]] ?? null;
  const desiredLimit = desiredLimits?.()?.[status] ?? 0;
  const hydratingLimit =
    !skipped &&
    active &&
    desiredLimit > 0 &&
    cardsState.value !== undefined &&
    loadedTickets.length < desiredLimit &&
    cardsState.more &&
    cardsState.failure === null;

  useEffect(() => {
    if (
      hydratingLimit &&
      cardsState.status === "ready" &&
      !cardsState.loadingMore
    ) {
      cardsState.showMore();
    }
  }, [hydratingLimit, cardsState]);

  const waitersRef = useRef<ColumnWaiter[]>([]);
  useEffect(() => {
    const waiters = waitersRef.current;
    if (waiters.length === 0) return;
    const remaining: ColumnWaiter[] = [];
    for (const waiter of waiters) {
      if (cardsState.loadingMore) {
        waiter.sawFetching = true;
        remaining.push(waiter);
        continue;
      }
      const done =
        skipped ||
        !active ||
        cardsState.failure !== null ||
        !cardsState.more ||
        pageCount > waiter.fromPageCount ||
        waiter.sawFetching;
      if (done) waiter.resolve();
      else remaining.push(waiter);
    }
    waitersRef.current = remaining;
  }, [
    skipped,
    active,
    cardsState.loadingMore,
    cardsState.failure,
    cardsState.more,
    pageCount,
  ]);

  // Flush any pending loadMore waiters if the column unmounts.
  useEffect(
    () => () => {
      for (const waiter of waitersRef.current.splice(0)) waiter.resolve();
    },
    [],
  );

  const loadMore = useCallback(() => {
    if (
      skipped ||
      !active ||
      cardsState.loadingMore ||
      cardsState.status !== "ready" ||
      !cardsState.more ||
      cardsState.failure !== null
    )
      return Promise.resolve();
    return new Promise<void>((resolve) => {
      waitersRef.current.push({
        fromPageCount: pageCount,
        sawFetching: false,
        resolve,
      });
      cardsState.showMore();
    });
  }, [skipped, active, cardsState, pageCount]);

  if (skipped) {
    return {
      status,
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
      loadMore: noopAsync,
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
    status,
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
    loadMore,
    retryCards: cardsState.retry,
  };
}

function applyColumnPatches(
  baseColumns: readonly ColumnHookResult[],
  patches: ReadonlyMap<string, PendingPlacement>,
  baseSignature: string,
): BoardColumn[] {
  const allSettled = baseColumns.every((column) => !column.loading);
  const activePatches = new Map<string, PendingPlacement>();
  for (const [id, patch] of patches) {
    if (allSettled && patch.atSignature !== baseSignature) {
      const presentInOtherColumn = baseColumns.some(
        (col) =>
          col.status !== patch.status &&
          col.tickets.some((item) => item.id === id),
      );
      const matchesTarget = Boolean(
        baseColumns
          .find((col) => col.status === patch.status)
          ?.tickets.some((item) => item.id === id),
      );
      if (matchesTarget && !presentInOtherColumn) continue;
    }
    activePatches.set(id, patch);
  }

  if (activePatches.size === 0) {
    return baseColumns.map((column) => ({
      status: column.status,
      tickets: column.tickets,
      total: column.total,
      hasNextPage: column.hasNextPage,
      paging: column.paging,
      loading: column.loading,
      error: column.error,
      current: column.current,
      failed: column.failed,
    }));
  }

  const result = baseColumns.map((column) => ({
    status: column.status,
    tickets: column.tickets.filter((item) => !activePatches.has(item.id)),
    total: column.total,
    hasNextPage: column.hasNextPage,
    paging: column.paging,
    loading: column.loading,
    error: column.error,
    current: column.current,
    failed: column.failed,
  }));

  for (const patch of activePatches.values()) {
    const target = result.find((column) => column.status === patch.status);
    if (!target) continue;
    const slot = patch.at ?? slotOf(target.tickets, patch.ticket);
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
    keepPreviousData: true,
  });
  const retryCounts = countsState.retry;

  // Fixed six status columns in display order for unconditional hook order.
  const col0 = useBoardColumnRead(
    ticketStatuses[0],
    requestFilter,
    countsState,
    active,
    desiredLimits,
  );
  const col1 = useBoardColumnRead(
    ticketStatuses[1],
    requestFilter,
    countsState,
    active,
    desiredLimits,
  );
  const col2 = useBoardColumnRead(
    ticketStatuses[2],
    requestFilter,
    countsState,
    active,
    desiredLimits,
  );
  const col3 = useBoardColumnRead(
    ticketStatuses[3],
    requestFilter,
    countsState,
    active,
    desiredLimits,
  );
  const col4 = useBoardColumnRead(
    ticketStatuses[4],
    requestFilter,
    countsState,
    active,
    desiredLimits,
  );
  const col5 = useBoardColumnRead(
    ticketStatuses[5],
    requestFilter,
    countsState,
    active,
    desiredLimits,
  );
  const rawColumns = useMemo(
    () => [col0, col1, col2, col3, col4, col5],
    [col0, col1, col2, col3, col4, col5],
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

  const displayed = useMemo(
    () => applyColumnPatches(rawColumns, patches, baseSignature),
    [rawColumns, patches, baseSignature],
  );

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
        boardStatus(ticket, requestFilter) === null
          ? null
          : latestRef.current.rawColumns.find(
              (column) =>
                !column.skipped &&
                column.status === ticket.status &&
                column.tickets.some((item) => item.id === ticket.id),
            )?.status;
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
    [boardCounts, key, requestFilter],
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
  }, [active, key, retryCounts]);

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

  const loadMore = useCallback(async (status: TicketStatus) => {
    const column = latestRef.current.rawColumns.find(
      (item) => item.status === status,
    );
    if (!column) return;
    await column.loadMore();
  }, []);

  const matches = useCallback(
    async (ticket: Ticket): Promise<boolean> => {
      if (!boardStatus(ticket, requestFilter)) return false;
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
    [requestFilter],
  );

  const confirmTicket = useCallback(
    (ticket: Ticket, move?: CountMove) => {
      patchGeneration.current += 1;
      setFreshTracker((current) => {
        const ids = new Set(current.ids);
        ids.add(ticket.id);
        return { ...current, ids, fresh: NO_FRESH };
      });
      const targetStatus = boardStatus(ticket, requestFilter);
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
        const colArgs = { status: col.status, filter: requestFilter };
        const inCol = col.tickets.some((item) => item.id === ticket.id);
        if (col.status !== targetStatus) {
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
          const insertAt = existingAt ?? slotOf(col.tickets, ticket);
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
            const source = observed === undefined ? origin : observed;
            if (source === targetStatus) return counts;
            const next = { ...counts };
            if (source) {
              const from = statusCountKey[source];
              if (!next[from]) return counts;
              next[from]--;
              next.total--;
            }
            if (targetStatus) {
              next[statusCountKey[targetStatus]]++;
              next.total++;
            }
            return next;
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
    [key, prime, requestFilter],
  );

  const placeTicket = useCallback(
    (ticket: BrowseTicket, at?: number): { status: string; index: number } => {
      let from = { status: "", index: -1 };
      for (const column of latestRef.current.displayed) {
        const index = column.tickets.findIndex((item) => item.id === ticket.id);
        if (index >= 0) {
          from = { status: column.status, index };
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
          status: boardStatus(ticket, requestFilter),
          ...(at !== undefined && { at }),
          atSignature,
        });
        return { key, byId: base };
      });
      return from;
    },
    [key, requestFilter],
  );

  return {
    columns: displayed,
    countsFailed: countsState.failure !== null,
    countsCurrent: countsState.current,
    retryCounts,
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
