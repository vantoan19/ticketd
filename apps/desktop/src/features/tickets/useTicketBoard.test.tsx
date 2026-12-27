// @vitest-environment jsdom
import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { FindFilter, Ticket } from "@/lib/api/client";
import { statusCountKey, ticketStatuses } from "@/lib/statuses";
import { useReplaced, useWrote } from "@/lib/workspace-reads";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { deferred, wrap } from "@/lib/workspace-reads/test-support";
import { useTicketBoard } from "./useTicketBoard";

// A card the board has not shown before, arriving once it has settled, is
// fresh and enters; a card that moved, a page the person asked for, and the
// first read are not.

const read = vi.hoisted(() => ({
  tickets: [] as Ticket[],
  failNext: false,
  countFilters: [] as FindFilter[],
  failCounts: false,
  pendingCount: null as Promise<void> | null,
  pendingCards: null as Promise<void> | null,
  pending: null as (() => Promise<void>) | null,
}));
vi.mock("@/lib/api/client", () => ({
  client: {
    findTicketRowPage: async (filter: FindFilter) => {
      if (read.pendingCards) await read.pendingCards;
      if (read.pending) await read.pending();
      if (read.failNext) throw new Error("read failed");
      return {
        rows: read.tickets.filter(
          (item) =>
            item.status === filter.status &&
            (!filter.availability ||
              item.availability === filter.availability) &&
            (!filter.project || item.project_id === filter.project),
        ),
        next_offset: null,
      };
    },
    countTickets: async (filter: FindFilter, moving: string[] = []) => {
      read.countFilters.push(filter);
      if (read.pending) await read.pending();
      if (read.failNext || read.failCounts) throw new Error("count failed");
      const matching = read.tickets.filter(
        (item) =>
          (!filter.status || item.status === filter.status) &&
          (!filter.availability || item.availability === filter.availability) &&
          (!filter.project || item.project_id === filter.project),
      );
      const pendingCount = read.pendingCount;
      read.pendingCount = null;
      if (pendingCount) await pendingCount;
      return {
        counted: Object.fromEntries(
          moving.map((id) => [
            id,
            matching.find((t) => t.id === id)?.status ?? null,
          ]),
        ),
        total: matching.length,
        ...Object.fromEntries(
          ticketStatuses.map((status) => [
            statusCountKey[status],
            matching.filter((item) => item.status === status).length,
          ]),
        ),
      };
    },
  },
}));

const ticket = (
  n: number,
  status = "Todo",
  project_id: string | null = null,
): Ticket =>
  ({
    id: String(n),
    local_number: n,
    reference: `T-${n}`,
    status,
    project_id,
  }) as Ticket;
const filter = { tags: [], project: null } as unknown as FindFilter;

beforeEach(() => {
  read.tickets = [ticket(1), ticket(2, "In review")];
  read.failNext = false;
  read.countFilters = [];
  read.failCounts = false;
  read.pendingCount = null;
  read.pendingCards = null;
  read.pending = null;
});

afterEach(() => {
  cleanup();
});

async function settled(view: { current: { columns: { loading: boolean }[] } }) {
  await waitFor(() =>
    expect(view.current.columns.every((c) => !c.loading)).toBe(true),
  );
}

it("reads all Board totals once and keeps an explicit status filter scoped", async () => {
  read.tickets = [ticket(1), ticket(2), ticket(3, "In review")];
  const { result, rerender } = renderHook(
    ({ activeFilter }: { activeFilter: FindFilter }) =>
      useTicketBoard(activeFilter, true),
    { initialProps: { activeFilter: filter }, wrapper: wrap() },
  );
  await settled(result);
  expect(read.countFilters.map((value) => value.status)).toEqual([undefined]);
  expect(result.current.columns.map((column) => column.total)).toEqual([
    2, 0, 1, 0, 0, 0,
  ]);

  rerender({ activeFilter: { ...filter, status: "In review" } });
  await settled(result);
  expect(read.countFilters.map((value) => value.status)).toEqual([
    undefined,
    "In review",
  ]);
  expect(result.current.columns.map((column) => column.total)).toEqual([
    0, 0, 1, 0, 0, 0,
  ]);
});

it("the first read shows no card as news", async () => {
  const { result } = renderHook(() => useTicketBoard(filter, true), {
    wrapper: wrap(),
  });
  await settled(result);
  expect(result.current.fresh.size).toBe(0);
});

it("a card added by a later refresh is fresh; a card that only moved is not", async () => {
  const signal = fakeChangeSignal();
  const { result } = renderHook(() => useTicketBoard(filter, true), {
    wrapper: wrap(signal),
  });
  await settled(result);
  read.tickets = [ticket(1, "In review"), ticket(2, "In review"), ticket(3)];
  await act(async () => {
    await signal.change();
  });
  await waitFor(() => expect([...result.current.fresh]).toEqual(["3"]));
});

it("a drop or status choice ends the news, so a moved card never re-enters", async () => {
  const { result } = renderHook(() => useTicketBoard(filter, true), {
    wrapper: wrap(),
  });
  await settled(result);
  read.tickets = [...read.tickets, ticket(3)];
  await act(async () => {
    await result.current.refresh();
  });
  expect([...result.current.fresh]).toEqual(["3"]);
  await act(async () => {
    result.current.placeTicket({ ...ticket(3), status: "Done" });
  });
  expect(result.current.fresh.size).toBe(0);
});

// The core lists a column highest number first, so a card shown at once in
// its new column must take that slot, or it moves when the core confirms.
const done = (result: { current: ReturnType<typeof useTicketBoard> }) =>
  result.current.columns
    .find((column) => column.status === "Done")
    ?.tickets.map((item) => item.reference);

it("a card placed at once takes its slot in the column's order, not the top", async () => {
  read.tickets = [
    ticket(10, "Done"),
    ticket(8, "Done"),
    ticket(2, "Done"),
    ticket(5),
    ticket(12),
    ticket(1),
  ];
  const { result } = renderHook(() => useTicketBoard(filter, true), {
    wrapper: wrap(),
  });
  await settled(result);
  await act(async () => {
    result.current.placeTicket({ ...ticket(5), status: "Done" });
  });
  expect(done(result)).toEqual(["T-10", "T-8", "T-5", "T-2"]);
  await act(async () => {
    result.current.placeTicket({ ...ticket(12), status: "Done" });
  });
  expect(done(result)).toEqual(["T-12", "T-10", "T-8", "T-5", "T-2"]);
  await act(async () => {
    result.current.placeTicket({ ...ticket(1), status: "Done" });
  });
  expect(done(result)).toEqual(["T-12", "T-10", "T-8", "T-5", "T-2", "T-1"]);
});

it("the slot is the one the core confirms, so a refresh moves nothing", async () => {
  read.tickets = [ticket(10, "Done"), ticket(2, "Done"), ticket(5)];
  const { result } = renderHook(() => useTicketBoard(filter, true), {
    wrapper: wrap(),
  });
  await settled(result);
  await act(async () => {
    result.current.placeTicket({ ...ticket(5), status: "Done" });
  });
  const placed = done(result);
  read.tickets = [ticket(10, "Done"), ticket(5, "Done"), ticket(2, "Done")];
  await act(async () => {
    await result.current.refresh();
  });
  expect(done(result)).toEqual(placed);
});

it("putting a card back uses the place it was given", async () => {
  read.tickets = [ticket(10, "Done"), ticket(2, "Done"), ticket(5)];
  const { result } = renderHook(() => useTicketBoard(filter, true), {
    wrapper: wrap(),
  });
  await settled(result);
  await act(async () => {
    result.current.placeTicket({ ...ticket(5), status: "Done" }, 0);
  });
  expect(done(result)).toEqual(["T-5", "T-10", "T-2"]);
});

// Device counters do not determine local order: the older imported ticket can
// have a much larger counter than a newer ticket from another device.
it("a mixed-device move takes the core slot before confirmation and stays there", async () => {
  const newer = { ...ticket(40, "Done"), reference: "T-AA1" };
  const middle = { ...ticket(37, "Done"), reference: "T-BD37" };
  const older = { ...ticket(34, "Done"), reference: "T-BD34" };
  const moved = { ...ticket(36), reference: "T-ZZ900" };
  read.tickets = [newer, middle, older, moved];
  const { result } = renderHook(() => useTicketBoard(filter, true), {
    wrapper: wrap(),
  });
  await settled(result);
  await act(async () => {
    result.current.placeTicket({ ...moved, status: "Done" });
  });
  expect(done(result)).toEqual(["T-AA1", "T-BD37", "T-ZZ900", "T-BD34"]);

  read.tickets = [newer, middle, { ...moved, status: "Done" }, older];
  await act(async () => {
    await result.current.refresh();
  });
  expect(done(result)).toEqual(["T-AA1", "T-BD37", "T-ZZ900", "T-BD34"]);
});

it("older payloads without local order remain movable without guessing from references", async () => {
  const legacy = { ...ticket(5), local_number: undefined };
  read.tickets = [
    { ...ticket(10, "Done"), local_number: null },
    ticket(2, "Done"),
    legacy,
  ];
  const { result } = renderHook(() => useTicketBoard(filter, true), {
    wrapper: wrap(),
  });
  await settled(result);
  await act(async () => {
    result.current.placeTicket({ ...legacy, status: "Done" });
  });
  expect(done(result)).toEqual(["T-5", "T-10", "T-2"]);
});

it("switching filters retains previous cards while loading and does not treat settled switch results as fresh", async () => {
  read.tickets = [ticket(1, "Todo", "proj-a"), ticket(2, "Todo", "proj-b")];
  const { result, rerender } = renderHook(
    ({ activeFilter }: { activeFilter: FindFilter }) =>
      useTicketBoard(activeFilter, true),
    {
      initialProps: {
        activeFilter: { tags: [], project: "proj-a" } as unknown as FindFilter,
      },
      wrapper: wrap(),
    },
  );
  await settled(result);
  expect(
    result.current.columns
      .find((c) => c.status === "Todo")
      ?.tickets.map((t) => t.reference),
  ).toEqual(["T-1"]);

  const gate = deferred<void>();
  read.pending = () => gate.promise;
  rerender({
    activeFilter: { tags: [], project: "proj-b" } as unknown as FindFilter,
  });

  // While proj-b is loading, proj-a's cards stay rendered instead of dropping to empty.
  const todoWhileLoading = result.current.columns.find(
    (c) => c.status === "Todo",
  )!;
  expect(todoWhileLoading.loading).toBe(true);
  expect(todoWhileLoading.tickets.map((t) => t.reference)).toEqual(["T-1"]);
  expect(todoWhileLoading.total).toBe(1);

  read.pending = null;
  await act(async () => {
    gate.resolve();
  });
  await settled(result);
  expect(
    result.current.columns
      .find((c) => c.status === "Todo")
      ?.tickets.map((t) => t.reference),
  ).toEqual(["T-2"]);
  expect(result.current.fresh.size).toBe(0);
});

it("confirmTicket updates declared column reads and totals directly and survives a failed refresh", async () => {
  read.tickets = [ticket(1, "Todo"), ticket(2, "Done")];
  const { result } = renderHook(() => useTicketBoard(filter, true), {
    wrapper: wrap(),
  });
  await settled(result);

  await act(async () => {
    const move = result.current.beginMove(ticket(1));
    result.current.confirmTicket(ticket(1, "Done"), move);
    move.finish();
  });

  const todoAfterConfirm = result.current.columns.find(
    (c) => c.status === "Todo",
  )!;
  const doneAfterConfirm = result.current.columns.find(
    (c) => c.status === "Done",
  )!;
  expect(todoAfterConfirm.tickets.map((t) => t.reference)).toEqual([]);
  expect(todoAfterConfirm.total).toBe(0);
  expect(doneAfterConfirm.tickets.map((t) => t.reference)).toEqual([
    "T-2",
    "T-1",
  ]);
  expect(doneAfterConfirm.total).toBe(2);

  // Even when a subsequent re-read fails, the declared-read fills remain intact.
  read.failNext = true;
  await act(async () => {
    await result.current.refresh();
  });
  const todoAfterFail = result.current.columns.find(
    (c) => c.status === "Todo",
  )!;
  const doneAfterFail = result.current.columns.find(
    (c) => c.status === "Done",
  )!;
  expect(todoAfterFail.failed).toBe(true);
  expect(todoAfterFail.tickets).toEqual([]);
  expect(doneAfterFail.tickets.map((t) => t.reference)).toEqual(["T-2", "T-1"]);
});

it("a grouped count sent before a saved move cannot replace confirmed totals", async () => {
  read.tickets = [ticket(1), ticket(2, "Done")];
  const { result } = renderHook(
    () => ({ board: useTicketBoard(filter, true), wrote: useWrote() }),
    { wrapper: wrap() },
  );
  await waitFor(() => expect(result.current.board.columns[0]?.total).toBe(1));
  const move = result.current.board.beginMove(ticket(1));
  const stale = deferred<void>();
  read.pendingCount = stale.promise;
  act(() => {
    void result.current.board.refresh();
  });
  await waitFor(() => expect(read.countFilters).toHaveLength(2));

  read.tickets = [ticket(1, "Done"), ticket(2, "Done")];
  read.failCounts = true;
  await act(async () => {
    const wrote = result.current.wrote();
    result.current.board.confirmTicket(read.tickets[0]!, move);
    move.finish();
    await wrote;
  });
  await waitFor(() => expect(result.current.board.countsFailed).toBe(true));
  const totals = () =>
    result.current.board.columns.map((column) => column.total);
  expect(totals()).toEqual([0, 0, 0, 2, 0, 0]);
  await act(async () => stale.resolve());
  expect(totals()).toEqual([0, 0, 0, 2, 0, 0]);
  expect(read.countFilters).toHaveLength(3);

  read.failCounts = false;
  await act(async () => result.current.board.retryFailed());
  expect(read.countFilters).toHaveLength(4);
  expect(result.current.board.countsFailed).toBe(false);
  expect(totals()).toEqual([0, 0, 0, 2, 0, 0]);
});

it("a grouped refresh that observes the move does not apply it again on confirmation", async () => {
  const moving = ticket(1, "Todo");
  const moved = { ...moving, status: "Done" };
  read.tickets = [moving, ticket(2, "Todo"), ticket(3, "Done")];
  const { result } = renderHook(
    () => ({ board: useTicketBoard(filter, true), wrote: useWrote() }),
    { wrapper: wrap() },
  );
  const totals = () =>
    result.current.board.columns.map((column) => column.total);
  await waitFor(() => expect(totals()).toEqual([2, 0, 0, 1, 0, 0]));
  const move = result.current.board.beginMove(moving);
  act(() => result.current.board.placeTicket(moved));

  const cardReads = deferred<void>();
  const overlappingCount = deferred<void>();
  read.pendingCards = cardReads.promise;
  read.pendingCount = overlappingCount.promise;
  read.tickets = [moved, ticket(2, "Todo"), ticket(3, "Done")];
  act(() => void result.current.board.refresh());
  await waitFor(() => expect(read.countFilters).toHaveLength(2));
  await act(async () => overlappingCount.resolve());
  read.pendingCards = null;
  read.failCounts = true;
  await act(async () => {
    const wrote = result.current.wrote();
    result.current.board.confirmTicket(moved, move);
    move.finish();
    await wrote;
  });
  expect(totals()).toEqual([1, 0, 0, 2, 0, 0]);
  await act(async () => cardReads.resolve());
  expect(totals()).toEqual([1, 0, 0, 2, 0, 0]);
  read.failCounts = false;
  await act(async () => result.current.board.retryFailed());
  expect(totals()).toEqual([1, 0, 0, 2, 0, 0]);
});

it("a confirmed move preserves unrelated refreshed totals after a failed count", async () => {
  const moving = ticket(1, "Todo");
  const moved = { ...moving, status: "Done" };
  read.tickets = [moving, ticket(2, "Todo"), ticket(3, "Done")];
  const { result } = renderHook(
    () => ({ board: useTicketBoard(filter, true), wrote: useWrote() }),
    { wrapper: wrap() },
  );
  const totals = () =>
    result.current.board.columns.map((column) => column.total);
  await waitFor(() => expect(totals()).toEqual([2, 0, 0, 1, 0, 0]));
  const move = result.current.board.beginMove(moving);
  act(() => result.current.board.placeTicket(moved));

  const cardReads = deferred<void>();
  const overlappingCount = deferred<void>();
  read.pendingCards = cardReads.promise;
  read.pendingCount = overlappingCount.promise;
  read.tickets = [
    moving,
    ticket(2, "Todo"),
    ticket(3, "Done"),
    ticket(4, "In review"),
  ];
  act(() => void result.current.board.refresh());
  await waitFor(() => expect(read.countFilters).toHaveLength(2));
  await act(async () => overlappingCount.resolve());
  read.tickets = [
    moved,
    ticket(2, "Todo"),
    ticket(3, "Done"),
    ticket(4, "In review"),
  ];
  read.pendingCards = null;
  read.failCounts = true;
  await act(async () => {
    const wrote = result.current.wrote();
    result.current.board.confirmTicket(moved, move);
    move.finish();
    await wrote;
  });
  expect(totals()).toEqual([1, 0, 1, 2, 0, 0]);
  await act(async () => cardReads.resolve());
  expect(totals()).toEqual([1, 0, 1, 2, 0, 0]);
  read.failCounts = false;
  await act(async () => result.current.board.retryFailed());
  expect(totals()).toEqual([1, 0, 1, 2, 0, 0]);
});

it("late grouped totals cannot replace the current filter or a replacement Workspace", async () => {
  read.tickets = [ticket(1, "Todo", "first"), ticket(2, "Done", "second")];
  const { result, rerender } = renderHook(
    ({ project }) => ({
      board: useTicketBoard({ ...filter, project }, true),
      replaced: useReplaced(),
    }),
    { initialProps: { project: "first" }, wrapper: wrap() },
  );
  await waitFor(() => expect(result.current.board.columns[0]?.total).toBe(1));
  const totals = () =>
    result.current.board.columns.map((column) => column.total);
  const priorFilter = deferred<void>();
  read.pendingCount = priorFilter.promise;
  act(() => {
    void result.current.board.refresh();
  });
  await waitFor(() => expect(read.countFilters).toHaveLength(2));

  rerender({ project: "second" });
  await waitFor(() => expect(totals()).toEqual([0, 0, 0, 1, 0, 0]));
  await act(async () => priorFilter.resolve());
  expect(totals()).toEqual([0, 0, 0, 1, 0, 0]);

  const priorWorkspace = deferred<void>();
  read.pendingCount = priorWorkspace.promise;
  act(() => {
    void result.current.board.refresh();
  });
  await waitFor(() => expect(read.countFilters).toHaveLength(4));
  read.tickets = [ticket(3, "In review", "second")];
  await act(async () => result.current.replaced());
  await waitFor(() => expect(totals()).toEqual([0, 0, 1, 0, 0, 0]));
  await act(async () => priorWorkspace.resolve());
  expect(totals()).toEqual([0, 0, 1, 0, 0, 0]);
  expect(read.countFilters.map((value) => value.project)).toEqual([
    "first",
    "first",
    "second",
    "second",
    "second",
  ]);
});

it.each(["Ready", "Blocked"] as const)(
  "counts a confirmed move out of %s and Undo even when totals fail",
  async (availability) => {
    const moving = { ...ticket(1), availability };
    read.tickets = [moving];
    const { result } = renderHook(
      () => useTicketBoard({ ...filter, availability }, true),
      { wrapper: wrap() },
    );
    await settled(result);
    expect(result.current.columns[0]?.total).toBe(1);
    const move = result.current.beginMove(moving);
    const moved = { ...moving, status: "In progress", availability: null };
    read.tickets = [moved];
    read.failCounts = true;
    await act(async () => {
      result.current.confirmTicket(moved, move);
      await result.current.refresh();
    });
    expect(result.current.columns.flatMap((c) => c.tickets)).toEqual([]);
    expect(result.current.columns.map((c) => c.total)).toEqual([
      0, 0, 0, 0, 0, 0,
    ]);
    const undo = result.current.beginMove(moved);
    read.tickets = [moving];
    await act(async () => {
      result.current.confirmTicket(moving, undo);
      await result.current.refresh();
    });
    expect(result.current.columns[0]?.total).toBe(1);
  },
);

it("counts both overlapping moves when a grouped read saw only the first write", async () => {
  const first = ticket(1);
  const second = ticket(2, "In progress");
  read.tickets = [first, second];
  const { result } = renderHook(() => useTicketBoard(filter, true), {
    wrapper: wrap(),
  });
  await settled(result);
  const a = result.current.beginMove(first);
  const b = result.current.beginMove(second);
  const movedFirst = ticket(1, "In progress");
  const movedSecond = ticket(2, "Done");
  const cards = deferred<void>();
  read.pendingCards = cards.promise;
  read.tickets = [movedFirst, second];
  act(() => void result.current.refresh());
  const totals = () => result.current.columns.map((c) => c.total);
  await waitFor(() => expect(totals()).toEqual([0, 2, 0, 0, 0, 0]));
  read.tickets = [movedFirst, movedSecond];
  read.failCounts = true;
  await act(async () => {
    result.current.confirmTicket(movedSecond, b);
    result.current.confirmTicket(movedFirst, a);
    cards.resolve();
    await result.current.refresh();
  });
  expect(totals()).toEqual([0, 1, 0, 1, 0, 0]);
});

it("keeps a new arrival in the source column when a confirmed move outlives the count", async () => {
  const moving = ticket(1);
  read.tickets = [moving, ticket(2), ticket(3, "Done")];
  const { result } = renderHook(() => useTicketBoard(filter, true), {
    wrapper: wrap(),
  });
  await settled(result);
  const move = result.current.beginMove(moving);
  read.tickets.push(ticket(4));
  await act(async () => result.current.refresh());
  expect(result.current.columns[0]?.total).toBe(3);
  const moved = ticket(1, "Done");
  read.tickets[0] = moved;
  read.failCounts = true;
  await act(async () => {
    result.current.confirmTicket(moved, move);
    await result.current.refresh();
  });
  expect(result.current.columns.map((c) => c.total)).toEqual([
    2, 0, 0, 2, 0, 0,
  ]);
});
