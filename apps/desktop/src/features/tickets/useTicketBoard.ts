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
  cardsFailed: boolean;
};

type PendingPlacement = {
  ticket: BrowseTicket;
  status: TicketStatus | null;
  at?: number;
  atSignature: string;
};

type MoveCounts = {
  key: string;
  counts: StatusCounts | undefined;
  pending: number;
};

type CountMove = {
  snapshot: MoveCounts;
  from: TicketStatus | undefined;
  finish: () => void;
  finished: boolean;
};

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
      cardsFailed: false,
    };
  }

  const failure = cardsState.failure ?? countsState.failure;
  const incompleteLimit =
    desiredLimit > 0 &&
    loadedTickets.length < desiredLimit &&
    (hydratingLimit || cardsState.failedMore);
  const loading =
    active &&
    !failure &&
    (cardsState.loadingMore ||
      cardsState.status === "loading" ||
      countsState.status === "loading" ||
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
        countsState.status === "ready" &&
        !hydratingLimit &&
        !cardsState.loadingMore) ||
      failure !== null,
    error: failure ? failure.sentence : "",
    failed: failure !== null,
    current:
      cardsState.value !== undefined &&
      countsState.value !== undefined &&
      cardsState.current &&
      countsState.current,
    signature,
    loadMore,
    retryCards: cardsState.retry,
    cardsFailed: cardsState.failure !== null,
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

  const countsState = useRead(statusCountsRead, requestFilter, {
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

  const counts = countsState.status === "ready" ? countsState.value : undefined;
  const latestRef = useRef({
    rawColumns,
    displayed,
    baseSignature,
    patches,
    counts,
  });
  useLayoutEffect(() => {
    latestRef.current = {
      rawColumns,
      displayed,
      baseSignature,
      patches,
      counts,
    };
  }, [rawColumns, displayed, baseSignature, patches, counts]);

  const moves = useRef(new Map<string, MoveCounts>());
  const beginMove = useCallback(
    (ticket: BrowseTicket): CountMove => {
      let snapshot = moves.current.get(key);
      if (!snapshot) {
        snapshot = { key, counts: latestRef.current.counts, pending: 0 };
        moves.current.set(key, snapshot);
      }
      snapshot.pending += 1;
      const current = snapshot;
      const from = latestRef.current.rawColumns.find(
        (column) =>
          !column.skipped &&
          column.status === ticket.status &&
          column.tickets.some((item) => item.id === ticket.id),
      )?.status;
      const move = {
        snapshot: current,
        from,
        finished: false,
        finish() {
          if (move.finished) return;
          move.finished = true;
          current.pending -= 1;
          if (current.pending === 0) moves.current.delete(key);
        },
      };
      return move;
    },
    [key],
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
      (column) => column.cardsFailed,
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
      if (
        ticket.trashed ||
        (requestFilter.status && requestFilter.status !== ticket.status) ||
        (requestFilter.availability &&
          requestFilter.availability !== ticket.availability)
      )
        return false;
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
      const targetStatus =
        ticket.trashed ||
        (requestFilter.availability &&
          requestFilter.availability !== ticket.availability)
          ? null
          : (ticket.status as TicketStatus);
      const existingAt = latestRef.current.patches.get(ticket.id)?.at;
      const columns = latestRef.current.rawColumns;
      const wasOnBoard =
        (move?.snapshot.key === key && move.from !== undefined) ||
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
      // A count started while the move was saving may already include it.
      // Reconcile against the pre-write counts, even if a follow-up read fails.
      const snapshot = move?.finished ? undefined : move?.snapshot;
      const departed = move?.from;
      move?.finish();
      if (
        snapshot?.key === key &&
        snapshot.counts &&
        departed &&
        departed !== targetStatus &&
        !requestFilter.availability
      ) {
        const from = statusCountKey[departed];
        const to =
          targetStatus &&
          (!requestFilter.status || requestFilter.status === targetStatus)
            ? statusCountKey[targetStatus]
            : undefined;
        const previous = snapshot.counts;
        if (previous[from] > 0) {
          const next = { ...previous, [from]: previous[from] - 1 };
          if (to) next[to] += 1;
          else next.total -= 1;
          snapshot.counts = next;
          fills.push(
            updateRead(statusCountsRead, requestFilter, (counts) => {
              // A newer count on either side may already contain this move.
              // Other columns can always retain their latest confirmed values.
              if (
                counts[from] !== previous[from] ||
                (to && counts[to] !== previous[to])
              )
                return counts;
              const updated = { ...counts, [from]: next[from] };
              if (to) updated[to] = next[to];
              else updated.total -= 1;
              return updated;
            }),
          );
        }
      }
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
          status:
            requestFilter.availability &&
            (ticket.status !== "Todo" ||
              requestFilter.availability !== ticket.availability)
              ? null
              : (ticket.status as TicketStatus),
          ...(at !== undefined && { at }),
          atSignature,
        });
        return { key, byId: base };
      });
      return from;
    },
    [key, requestFilter.availability],
  );

  return {
    columns: displayed,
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
