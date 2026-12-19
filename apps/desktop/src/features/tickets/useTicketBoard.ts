import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { client, type FindFilter, type Ticket } from "@/lib/api/client";
import { ticketStatuses, type TicketStatus } from "@/lib/statuses";
import {
  skip,
  updatePagedRead,
  updateRead,
  usePagedRead,
  usePrime,
  useRead,
  type Fill,
} from "@/lib/workspace-reads";
import {
  PAGE_SIZE,
  boardColumnCardsRead,
  boardColumnCountRead,
  mergeTicketPreservingSummary,
} from "./ticket-workspace-reads";

const EMPTY_TICKETS: Ticket[] = [];
const NO_FRESH: ReadonlySet<string> = new Set();

export type BoardColumn = {
  status: TicketStatus;
  tickets: Ticket[];
  total: number | null;
  loading: boolean;
  error: string;
  current: boolean;
  failed: boolean;
  retry: () => Promise<void>;
};

type ColumnWaiter = {
  fromPageCount: number;
  sawFetching: boolean;
  resolve: () => void;
};

type ColumnHookResult = {
  status: TicketStatus;
  skipped: boolean;
  tickets: Ticket[];
  pageCount: number;
  total: number | null;
  loading: boolean;
  initialSettled: boolean;
  error: string;
  failed: boolean;
  current: boolean;
  signature: string;
  loadMore: () => Promise<void>;
  retry: () => Promise<void>;
};

type PendingPlacement = {
  ticket: Ticket;
  status: TicketStatus;
  at?: number;
  atSignature: string;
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
function slotOf(column: readonly Ticket[], ticket: Ticket) {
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

function useBoardColumnRead(
  status: TicketStatus,
  filter: FindFilter,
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
  const countState = useRead(boardColumnCountRead, args, {
    active,
    keepPreviousData: true,
  });

  const loadedTickets = cardsState.value?.tickets ?? EMPTY_TICKETS;
  const pageCount = cardsState.value?.pageCount ?? 0;
  const countTotal = countState.value?.total ?? null;
  const desiredLimit = desiredLimits?.()?.[status] ?? 0;
  const hydratingLimit =
    !skipped &&
    active &&
    desiredLimit > 0 &&
    cardsState.value !== undefined &&
    loadedTickets.length < desiredLimit &&
    (countTotal === null || loadedTickets.length < countTotal) &&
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
      cardsState.failure !== null ||
      countTotal === null ||
      loadedTickets.length >= countTotal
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
  }, [
    skipped,
    active,
    cardsState,
    countTotal,
    loadedTickets.length,
    pageCount,
  ]);

  const retry = useCallback(async () => {
    if (skipped) return;
    await Promise.all([cardsState.retry(), countState.retry()]);
  }, [skipped, cardsState, countState]);

  if (skipped) {
    return {
      status,
      skipped: true,
      tickets: EMPTY_TICKETS,
      pageCount: 0,
      total: 0,
      loading: false,
      initialSettled: true,
      error: "",
      failed: false,
      current: true,
      signature: "skipped",
      loadMore: noopAsync,
      retry: noopAsync,
    };
  }

  const failure = cardsState.failure ?? countState.failure;
  const incompleteLimit =
    desiredLimit > 0 &&
    loadedTickets.length < desiredLimit &&
    (hydratingLimit ||
      (cardsState.failedMore &&
        countTotal !== null &&
        loadedTickets.length < countTotal));
  const loading =
    active &&
    !failure &&
    (cardsState.loadingMore ||
      cardsState.status === "loading" ||
      countState.status === "loading" ||
      hydratingLimit);
  const total =
    incompleteLimit ||
    cardsState.value === undefined ||
    countState.value === undefined
      ? null
      : countTotal;
  const signature = `${pageCount}:${total ?? "x"}:${loadedTickets
    .map(
      (item) =>
        `${item.id}@${item.status}:${item.title}:${item.updated_at ?? ""}:${item.progress_summary?.activity_id ?? ""}`,
    )
    .join(",")}`;

  return {
    status,
    skipped: false,
    tickets: loadedTickets,
    pageCount,
    total,
    loading,
    initialSettled:
      (cardsState.status === "ready" &&
        countState.status === "ready" &&
        !hydratingLimit &&
        !cardsState.loadingMore) ||
      failure !== null,
    error: failure ? failure.sentence : "",
    failed: failure !== null,
    current:
      cardsState.value !== undefined &&
      countState.value !== undefined &&
      cardsState.current &&
      countState.current,
    signature,
    loadMore,
    retry,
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
      loading: column.loading,
      error: column.error,
      current: column.current,
      failed: column.failed,
      retry: column.retry,
    }));
  }

  const inTargetBeforePatch = new Set<string>();
  for (const [, patch] of activePatches) {
    const existsInTarget = baseColumns
      .find((col) => col.status === patch.status)
      ?.tickets.some((item) => item.id === patch.ticket.id);
    if (existsInTarget) inTargetBeforePatch.add(patch.ticket.id);
  }

  const result = baseColumns.map((column) => {
    let total = column.total;
    const kept: Ticket[] = [];
    for (const item of column.tickets) {
      const patch = activePatches.get(item.id);
      if (!patch) {
        kept.push(item);
        continue;
      }
      if (patch.status !== column.status && total !== null) {
        total = Math.max(0, total - 1);
      }
    }
    return {
      status: column.status,
      tickets: kept,
      total,
      loading: column.loading,
      error: column.error,
      current: column.current,
      failed: column.failed,
      retry: column.retry,
    };
  });

  for (const [, patch] of activePatches) {
    const target = result.find((column) => column.status === patch.status);
    if (!target) continue;
    const slot = patch.at ?? slotOf(target.tickets, patch.ticket);
    target.tickets = [
      ...target.tickets.slice(0, slot),
      patch.ticket,
      ...target.tickets.slice(slot),
    ];
    if (!inTargetBeforePatch.has(patch.ticket.id) && target.total !== null) {
      target.total += 1;
    }
  }

  return result;
}

/**
 * Independent declared reads per Board column; one refresh owner via workspace
 * reads, core owns matching/ordering, desktop owns pages and optimistic placement.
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

  // Fixed six status columns in display order for unconditional hook order.
  const col0 = useBoardColumnRead(
    ticketStatuses[0],
    requestFilter,
    active,
    desiredLimits,
  );
  const col1 = useBoardColumnRead(
    ticketStatuses[1],
    requestFilter,
    active,
    desiredLimits,
  );
  const col2 = useBoardColumnRead(
    ticketStatuses[2],
    requestFilter,
    active,
    desiredLimits,
  );
  const col3 = useBoardColumnRead(
    ticketStatuses[3],
    requestFilter,
    active,
    desiredLimits,
  );
  const col4 = useBoardColumnRead(
    ticketStatuses[4],
    requestFilter,
    active,
    desiredLimits,
  );
  const col5 = useBoardColumnRead(
    ticketStatuses[5],
    requestFilter,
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

  const latestRef = useRef({ rawColumns, displayed, baseSignature, patches });
  useLayoutEffect(() => {
    latestRef.current = { rawColumns, displayed, baseSignature, patches };
  }, [rawColumns, displayed, baseSignature, patches]);

  const refresh = useCallback(async () => {
    if (!active) return;
    const genAtStart = patchGeneration.current;
    setFreshTracker((current) => ({ ...current, fresh: NO_FRESH }));
    await Promise.all(
      latestRef.current.rawColumns
        .filter((column) => !column.skipped)
        .map((column) => column.retry()),
    );
    if (patchGeneration.current === genAtStart) {
      setPatchState((current) =>
        current.key === key && current.byId.size > 0
          ? { key, byId: EMPTY_PATCHES }
          : current,
      );
    }
  }, [active, key]);

  const retryFailed = useCallback(async () => {
    if (!active) return;
    const failedColumns = latestRef.current.rawColumns.filter(
      (column) => !column.skipped && column.failed,
    );
    if (failedColumns.length === 0) {
      await refresh();
      return;
    }
    await Promise.all(failedColumns.map((column) => column.retry()));
  }, [active, refresh]);

  const loadMore = useCallback(async (status: TicketStatus) => {
    const column = latestRef.current.rawColumns.find(
      (item) => item.status === status,
    );
    if (!column) return;
    await column.loadMore();
  }, []);

  const matches = useCallback(
    async (ticket: Ticket): Promise<boolean> => {
      if (requestFilter.status && requestFilter.status !== ticket.status)
        return false;
      // Ask the core with the same filters. A newly moved card can be beyond the loaded prefix.
      for (let offset = 0; ; offset += PAGE_SIZE) {
        const page = await client.findTickets({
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
    (ticket: Ticket) => {
      patchGeneration.current += 1;
      setFreshTracker((current) => {
        const ids = new Set(current.ids);
        ids.add(ticket.id);
        return { ...current, ids, fresh: NO_FRESH };
      });
      const targetStatus = ticket.trashed
        ? null
        : (ticket.status as TicketStatus);
      const existingAt = latestRef.current.patches.get(ticket.id)?.at;
      const fills: Fill[] = [];
      for (const col of latestRef.current.rawColumns) {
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
            updateRead(boardColumnCountRead, colArgs, (counts) => ({
              ...counts,
              total: Math.max(0, counts.total - 1),
            })),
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
        } else {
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
            updateRead(boardColumnCountRead, colArgs, (counts) => ({
              ...counts,
              total: counts.total + 1,
            })),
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
    (ticket: Ticket, at?: number): { status: string; index: number } => {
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
          status: ticket.status as TicketStatus,
          ...(at !== undefined && { at }),
          atSignature,
        });
        return { key, byId: base };
      });
      return from;
    },
    [key],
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
    placeTicket,
    key,
  };
}
