// @vitest-environment jsdom
// A ticket recalled from a place is checked once against the core. Only a
// missing ticket, or one whose Trash state no longer fits the scope, closes it,
// and only the latest recall may say so.
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { PlaceStore } from "@/app/navigation";
import type { FindFilter, Ticket } from "@/lib/api/client";
import { setPreference } from "@/lib/preferences";
import { bridgeDefault } from "@/test/bridge-defaults";
import { deferred, settle, wrap } from "@/lib/workspace-reads/test-support";
import { ALL_TICKETS, type TicketsPlace } from "./tickets-place";
import { useTicketWorkspace } from "./useTicketWorkspace";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", async () => ({
  invoke: (await import("@/test/ticket-row-fixtures")).withTicketRowFixtures(
    bridge.invoke,
  ),
}));

const ticket: Ticket = {
  id: "1",
  reference: "T-KQ1",
  title: "Recalled",
  body: "",
  status: "Todo",
  trashed: false,
  tags: [],
  project_id: null,
  plan_id: null,
  availability: "Ready",
  parent: null,
  children: [],
  prerequisites: [],
};
const place = (selected: string | null): TicketsPlace => ({
  filters: {
    query: "",
    plan: "",
    status: "",
    availability: "",
    tags: "",
    tagGroups: [],
    family: "",
    source: "all",
  },
  selected,
  expanded: false,
  scroll: 0,
  planView: "overview",
});
function store(): PlaceStore {
  const kept = new Map<string, unknown>();
  return {
    recall: ((destination: string, key: string) =>
      kept.get(`${destination}/${key}`)) as PlaceStore["recall"],
    remember: (destination, key, value) =>
      void kept.set(`${destination}/${key}`, value),
    forget: (destination, key) => void kept.delete(`${destination}/${key}`),
  };
}
const TRASH = "trash:all:";
const UNLINKED = "all:unlinked:";
const tagVocabulary = {
  groups: [],
  tags: [{ id: "board", name: "board", group_id: null }],
  read_only: false,
};
const privateStatus = {
  id: "private-ready",
  name: "Ready to write",
  kind: "Todo",
  color: "neutral",
  default: true,
};
const privateProject = {
  id: "p1",
  name: "Press",
  path: "/press",
  paths: ["/press"],
  status_source: "private",
  statuses: [privateStatus],
};

function workspace(places: PlaceStore) {
  return renderHook(
    () => useTicketWorkspace(vi.fn(), vi.fn(), { places, active: true }),
    { wrapper: wrap() },
  );
}
function answer(shown: (reference: string) => Promise<unknown>) {
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) =>
      command === "show_ticket"
        ? shown(args?.reference as string)
        : bridgeDefault(command, args),
  );
}

beforeEach(() => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  bridge.invoke.mockReset();
});

test("a recalled ticket stays open when its check fails for any reason but not_found", async () => {
  answer(async () => {
    throw { code: "failed", message: "database is busy" };
  });
  const { result } = workspace(store());
  await settle();
  act(() => result.current.restore(ALL_TICKETS, "T-KQ1"));
  await settle();
  expect(result.current.selected).toBe("T-KQ1");
});

test("No project preserves a saved private status without using it to filter tickets", async () => {
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) =>
      command === "list_projects"
        ? [privateProject]
        : bridgeDefault(command, args),
  );
  const places = store();
  const remembered = place(null);
  remembered.filters.status = privateStatus.id;
  places.remember("tickets", UNLINKED, remembered);
  const { result } = workspace(places);
  act(() => result.current.scope("all", "unlinked"));
  await vi.waitFor(() =>
    expect(result.current.statusMissing).toEqual({
      name: "Ready to write",
      reason: "Unavailable in this view",
    }),
  );
  expect(result.current.status).toBe("");
  expect(places.recall("tickets", UNLINKED)?.filters.status).toBe(
    privateStatus.id,
  );
});

test("a private Project restores a filtered list and Board when Workspace statuses fail to load", async () => {
  const places = store();
  const remembered = place(null);
  remembered.filters.status = privateStatus.id;
  places.remember("tickets", "all:p1:", remembered);
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "list_projects") return [privateProject];
      if (command === "workspace_status_columns")
        throw new Error("Workspace catalog unavailable");
      if (command === "find_tickets_with_updates") {
        const filter = args?.filter as FindFilter;
        if (
          filter.project === privateProject.id &&
          filter.project_statuses?.includes(privateStatus.id)
        )
          return [
            {
              ticket: { ...ticket, project_id: privateProject.id },
              latest_update: null,
            },
          ];
        return [];
      }
      return bridgeDefault(command, args);
    },
  );
  try {
    const { result } = workspace(places);
    act(() => result.current.restore("all:p1:", null));
    await vi.waitFor(() => {
      expect(result.current.status).toBe(privateStatus.id);
      expect(result.current.statusLayout.failure).toBeNull();
      expect(result.current.tickets.map(({ id }) => id)).toEqual([ticket.id]);
    });

    act(() => setPreference("ticketLayout", "board"));
    await vi.waitFor(() => {
      expect(
        result.current.board.columns
          .find(({ id }) => id === privateStatus.id)
          ?.tickets.map(({ id }) => id),
      ).toEqual([ticket.id]);
    });
  } finally {
    setPreference("ticketLayout", "list");
  }
});

test("a saved Workspace status stays paused in a private Project while its label loads and retries", async () => {
  const places = store();
  const projectPlace = "all:p1:";
  const sharedStatus = {
    ...privateStatus,
    id: "1bfcbb98-3271-4405-9f83-9cee63ea9335",
    name: "Workspace ready",
  };
  const remembered = place(null);
  remembered.filters.status = sharedStatus.id;
  places.remember("tickets", projectPlace, remembered);
  const catalog = deferred<(typeof sharedStatus)[]>();
  let catalogResult = catalog.promise;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "list_projects") return [privateProject];
      if (command === "workspace_status_columns") return catalogResult;
      if (command === "find_tickets_with_updates") {
        const filter = args?.filter as FindFilter;
        if (
          filter.project === privateProject.id &&
          !filter.project_statuses?.length
        )
          return [
            {
              ticket: { ...ticket, project_id: privateProject.id },
              latest_update: null,
            },
          ];
        return [];
      }
      return bridgeDefault(command, args);
    },
  );
  const { result } = workspace(places);
  act(() => result.current.restore(projectPlace, null));
  await vi.waitFor(() =>
    expect(result.current.tickets.map(({ id }) => id)).toEqual([ticket.id]),
  );
  const placeholder = {
    name: "Saved status",
    reason: "Unavailable in this view",
  };
  expect(result.current.statusMissing).toEqual(placeholder);
  await act(async () =>
    catalog.reject(new Error("Workspace catalog unavailable")),
  );
  await vi.waitFor(() =>
    expect(result.current.statusLayout.failure).not.toBeNull(),
  );
  expect(result.current.statusMissing).toEqual(placeholder);
  expect(result.current.statusFilter).toBe(sharedStatus.id);
  expect(places.recall("tickets", projectPlace)?.filters.status).toBe(
    sharedStatus.id,
  );

  catalogResult = Promise.resolve([sharedStatus]);
  await act(() => result.current.statusLayout.retry());
  await vi.waitFor(() =>
    expect(result.current.statusMissing).toEqual({
      ...placeholder,
      name: "Workspace ready",
    }),
  );
  expect(result.current.status).toBe("");
  expect(result.current.statusLayout.failure).toBeNull();
});

test.each([
  { mixed: true, plan: "", probeFailures: 0, inPlan: false },
  { mixed: false, plan: "", probeFailures: 0, inPlan: false },
  { mixed: false, plan: "mixed-plan", probeFailures: 0, inPlan: false },
  { mixed: true, plan: "workspace-plan", probeFailures: 0, inPlan: false },
  { mixed: true, plan: "workspace-plan", probeFailures: 0, inPlan: true },
  { mixed: false, plan: "mixed-plan", probeFailures: 1, inPlan: false },
  { mixed: true, plan: "workspace-plan", probeFailures: 1, inPlan: false },
  { mixed: false, plan: "mixed-plan", probeFailures: Infinity, inPlan: false },
])(
  "a jump checks the named status in the remaining scope (mixed: $mixed, Plan: $plan, in Plan: $inPlan, probe failures: $probeFailures)",
  async ({ mixed, plan, probeFailures, inPlan }) => {
    const places = store();
    const sharedStatus = { ...privateStatus, id: "workspace-ready" };
    const target = { ...ticket, plan_id: inPlan ? plan : null };
    const remembered = place(null);
    remembered.filters = {
      ...remembered.filters,
      plan,
      status: sharedStatus.id,
      tags: "board",
    };
    let allTicketsLayoutFailures = 0;
    bridge.invoke.mockImplementation(
      async (command: string, args?: Record<string, unknown>) => {
        if (command === "list_projects") return mixed ? [privateProject] : [];
        if (command === "ticket_tag_vocabulary") return tagVocabulary;
        if (command === "show_ticket") return target;
        if (command === "workspace_status_columns") return [sharedStatus];
        if (command === "board_status_layout") {
          const filter = args?.filter as FindFilter;
          if (!filter.plan && allTicketsLayoutFailures > 0) {
            allTicketsLayoutFailures--;
            throw new Error("Layout unavailable");
          }
          const mixedScope = filter.plan ? filter.plan === "mixed-plan" : mixed;
          return mixedScope
            ? { scope: "kinds", columns: [] }
            : { scope: "workspace", columns: [sharedStatus] };
        }
        if (
          command === "find_tickets_with_updates" &&
          args?.projection === "metadata"
        ) {
          const filter = args.filter as FindFilter;
          const matchesPlan =
            inPlan && filter.plan === plan && !filter.project_statuses?.length;
          return { items: matchesPlan ? [target] : [], omitted: false };
        }
        return bridgeDefault(command, args);
      },
    );
    const { result } = workspace(places);
    act(() => result.current.scope("all", "unlinked"));
    await settle();
    places.remember("tickets", ALL_TICKETS, remembered);
    allTicketsLayoutFailures = probeFailures;

    act(() => void result.current.jump(ticket.reference, false));
    const statusPaused = mixed && !inPlan;
    const layoutUnavailable = probeFailures === Infinity;
    await vi.waitFor(() => {
      expect(result.current.tags).toBe("");
      expect(result.current.plan).toBe(inPlan ? plan : "");
      expect(result.current.statusFilter).toBe(
        statusPaused || layoutUnavailable ? sharedStatus.id : "",
      );
      if (statusPaused) {
        expect(result.current.statusMissing?.name).toBe(sharedStatus.name);
      }
      if (layoutUnavailable) {
        expect(result.current.statusLayout.failure).not.toBeNull();
      }
    });
    expect(places.recall("tickets", ALL_TICKETS)?.filters).toEqual(
      remembered.filters,
    );
  },
);

test("a palette jump clears a named filter made active by a retained tag", async () => {
  const places = store();
  const remembered = place(null);
  remembered.filters = {
    ...remembered.filters,
    status: privateStatus.id,
    tags: "board",
  };
  const target = {
    ...ticket,
    status: "In review",
    project_id: privateProject.id,
    tags: ["board"],
  };
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "list_projects") return [privateProject];
      if (command === "ticket_tag_vocabulary") return tagVocabulary;
      if (command === "show_ticket") return target;
      const filter = args?.filter as FindFilter | undefined;
      const tagged = filter?.tag_ids?.includes("board");
      if (command === "board_status_layout")
        return tagged
          ? { scope: "project", columns: [privateStatus] }
          : { scope: "kinds", columns: [] };
      if (
        command === "find_tickets_with_updates" &&
        args?.projection === "metadata"
      )
        return { items: tagged ? [target] : [], omitted: false };
      return bridgeDefault(command, args);
    },
  );
  const { result } = workspace(places);
  act(() => result.current.scope("all", "unlinked"));
  await settle();
  places.remember("tickets", ALL_TICKETS, remembered);
  act(() => result.current.restore(ALL_TICKETS, null));
  await vi.waitFor(() => expect(result.current.status).toBe(privateStatus.id));
  act(() => void result.current.jump(ticket.reference, false));
  await vi.waitFor(() => expect(result.current.statusFilter).toBe(""));
  expect(result.current.tags).toBe("board");
  expect(places.recall("tickets", ALL_TICKETS)?.filters.status).toBe(
    privateStatus.id,
  );
});

test("a recalled ticket that is not found closes", async () => {
  answer(async () => {
    throw { code: "not_found", message: "no such ticket" };
  });
  const { result } = workspace(store());
  await settle();
  act(() => result.current.restore(ALL_TICKETS, "T-KQ1"));
  await vi.waitFor(() => expect(result.current.selected).toBeNull());
});

test("an earlier recall's answer cannot close the ticket a later recall opened", async () => {
  const places = store();
  places.remember("tickets", TRASH, place("T-KQ1"));
  const first = deferred<Ticket>();
  let reads = 0;
  // The first check waits; by the time it answers, the ticket is in Trash.
  answer(async () =>
    ++reads === 1 ? first.promise : { ...ticket, trashed: true },
  );
  const { result } = workspace(places);
  await settle();
  act(() => result.current.restore(ALL_TICKETS, "T-KQ1"));
  act(() => result.current.scope("trash"));
  await settle();
  await act(async () => first.resolve({ ...ticket, trashed: true }));
  expect(result.current.selected).toBe("T-KQ1");
});

test("a delayed recall not_found cannot close a ticket explicitly reopened after another selection", async () => {
  const places = store();
  const first = deferred<Ticket>();
  let reads = 0;
  answer(async () => (++reads === 1 ? first.promise : ticket));
  const { result } = workspace(places);
  await settle();
  act(() => result.current.restore(ALL_TICKETS, "T-KQ1"));
  act(() => result.current.setSelected("T-KQ2"));
  act(() => result.current.setSelected("T-KQ1"));
  await act(async () =>
    first.reject({ code: "not_found", message: "no such ticket" }),
  );
  await settle();
  expect(result.current.selected).toBe("T-KQ1");
});

test("scrolling a ticket in Inbox (active=false) does not overwrite Tickets reading position", async () => {
  const places = store();
  places.remember("tickets", ALL_TICKETS, {
    ...place("T-KQ1"),
    reading: 240,
  });
  const { result, rerender } = renderHook(
    ({ active }: { active: boolean }) =>
      useTicketWorkspace(vi.fn(), vi.fn(), { places, active }),
    { initialProps: { active: true }, wrapper: wrap() },
  );
  await settle();
  act(() => result.current.setSelected("T-KQ1"));
  act(() => result.current.reading.remember("T-KQ1", 240));
  expect(places.recall("tickets", ALL_TICKETS)?.reading).toBe(240);

  rerender({ active: false });
  act(() => result.current.reading.remember("T-KQ1", 999));
  expect(places.recall("tickets", ALL_TICKETS)?.reading).toBe(240);
});

test("a jump that temporarily clears filters keeps the original page count in Place and restores it on close", async () => {
  const places = store();
  const tagged: Ticket = { ...ticket, id: "1", reference: "T-KQ1", tags: [] };
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "show_ticket") return tagged;
      if (command === "ticket_tag_vocabulary") return tagVocabulary;
      if (command === "find_tickets_with_updates") {
        const request = args as
          { filter?: FindFilter; projection?: string } | undefined;
        if (request?.projection === "metadata") {
          return {
            items: request.filter?.tag_ids?.length
              ? []
              : [
                  {
                    id: tagged.id,
                    reference: tagged.reference,
                    title: tagged.title,
                    status: tagged.status,
                    trashed: tagged.trashed,
                    tags: tagged.tags,
                    project_id: tagged.project_id,
                    plan_id: tagged.plan_id,
                    availability: tagged.availability,
                  },
                ],
            omitted: false,
          };
        }
        return [{ ticket: tagged, latest_update: null }];
      }
      return bridgeDefault(command, args);
    },
  );
  const { result } = workspace(places);
  await settle();
  act(() => {
    result.current.setTags("board");
  });
  act(() => {
    result.current.showMore();
    result.current.showMore();
  });
  await vi.waitFor(() => {
    expect(result.current.pages).toBe(3);
    expect(places.recall("tickets", ALL_TICKETS)?.pages).toBe(3);
  });

  act(() => void result.current.jump("T-KQ1", false));
  await vi.waitFor(() => expect(result.current.tags).toBe(""));
  // Place keeps the original filters and original page count while the jump is active.
  expect(places.recall("tickets", ALL_TICKETS)?.filters.tags).toBe("board");
  expect(places.recall("tickets", ALL_TICKETS)?.pages).toBe(3);

  act(() => result.current.setSelected(null));
  await vi.waitFor(() => {
    expect(result.current.tags).toBe("board");
    expect(result.current.pages).toBe(3);
  });
});

test("switching scope clears a pending Next-page selection so it cannot open a ticket in the new scope", async () => {
  const readyTickets = Array.from({ length: 50 }, (_, index) => ({
    ...ticket,
    id: `r-${index + 1}`,
    reference: `T-RD${index + 1}`,
    title: `Ready ${index + 1}`,
  }));
  const allTickets = Array.from({ length: 60 }, (_, index) => ({
    ...ticket,
    id: `a-${index + 1}`,
    reference: `T-AL${index + 1}`,
    title: `All ${index + 1}`,
  }));
  const pageTwo = deferred<Ticket[]>();
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (
        command === "find_tickets" ||
        command === "find_tickets_with_updates"
      ) {
        const filter = (
          args as {
            filter?: {
              availability?: string | null;
              offset?: number;
              limit?: number;
            };
          }
        )?.filter;
        const pool =
          filter?.availability === "Ready" ? readyTickets : allTickets;
        if (filter?.availability === "Ready" && (filter.offset ?? 0) >= 50) {
          const items = await pageTwo.promise;
          return command === "find_tickets"
            ? items
            : items.map((item) => ({ ticket: item, latest_update: null }));
        }
        const slice = pool.slice(
          filter?.offset ?? 0,
          (filter?.offset ?? 0) + (filter?.limit ?? 50),
        );
        return command === "find_tickets"
          ? slice
          : slice.map((item) => ({ ticket: item, latest_update: null }));
      }
      if (command === "count_tickets") {
        const base = bridgeDefault(command, args) as Record<string, number>;
        return { ...base, total: 60, todo: 60 };
      }
      return bridgeDefault(command, args);
    },
  );
  const places = store();
  const { result } = workspace(places);
  await settle();
  act(() => result.current.scope("ready"));
  await vi.waitFor(() => expect(result.current.tickets).toHaveLength(50));
  act(() => result.current.setSelected("T-RD50"));
  // Pressing Next on the 50th row starts loading page 2 with pendingNext = 50.
  act(() => result.current.openAdjacent(1));

  // Switch to All tickets (which has 50+ tickets loaded or seeded with 2 pages) before page 2 arrives.
  places.remember("tickets", ALL_TICKETS, {
    ...place(null),
    pages: 2,
  });
  act(() => result.current.scope("all"));
  await vi.waitFor(() => expect(result.current.tickets).toHaveLength(60));
  expect(result.current.selected).toBeNull();
  pageTwo.resolve([]);
});

test("walking the list tells the app in the same update, and recalling a place does not", async () => {
  answer(async () => ticket);
  const walked: (string | null)[] = [];
  const { result } = renderHook(
    () =>
      useTicketWorkspace(vi.fn(), vi.fn(), {
        places: store(),
        active: true,
        onWalk: (reference) => walked.push(reference),
      }),
    { wrapper: wrap() },
  );
  await settle();
  act(() => result.current.restore(ALL_TICKETS, "T-KQ1"));
  await settle();
  expect(walked).toEqual([]);
  act(() => {
    result.current.setSelected("T-KQ2");
    expect(walked).toEqual(["T-KQ2"]);
  });
});

test("holding an arrow key settles on the right ticket and Back recall returns to the previous place", async () => {
  const listed = Array.from({ length: 10 }, (_, index) => ({
    ...ticket,
    id: String(index + 1),
    reference: `T-KQ${index + 1}`,
    title: `Ticket ${index + 1}`,
  }));
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "show_ticket") {
        const ref = args?.reference as string;
        return listed.find((item) => item.reference === ref) ?? ticket;
      }
      if (command === "find_tickets_with_updates") {
        return listed.map((item) => ({ ticket: item, latest_update: null }));
      }
      if (command === "count_tickets") {
        const base = bridgeDefault(command, args) as Record<string, number>;
        return { ...base, total: listed.length, todo: listed.length };
      }
      return bridgeDefault(command, args);
    },
  );
  const places = store();
  const walked: (string | null)[] = [];
  const { result } = renderHook(
    () =>
      useTicketWorkspace(vi.fn(), vi.fn(), {
        places,
        active: true,
        onWalk: (reference) => walked.push(reference),
      }),
    { wrapper: wrap() },
  );
  await vi.waitFor(() => expect(result.current.tickets).toHaveLength(10));

  act(() => result.current.setSelected("T-KQ1"));
  expect(result.current.selected).toBe("T-KQ1");
  expect(walked).toEqual(["T-KQ1"]);
  walked.length = 0;

  // Rapid held-arrow steps settle on T-KQ6.
  for (let step = 0; step < 5; step += 1) {
    act(() => result.current.openAdjacent(1));
  }
  expect(result.current.selected).toBe("T-KQ6");
  expect(walked).toEqual(["T-KQ2", "T-KQ3", "T-KQ4", "T-KQ5", "T-KQ6"]);
  expect(places.recall("tickets", ALL_TICKETS)?.selected).toBe("T-KQ6");

  // Back restores the earlier place without firing onWalk.
  walked.length = 0;
  act(() => result.current.restore(ALL_TICKETS, "T-KQ1"));
  await settle();
  expect(result.current.selected).toBe("T-KQ1");
  expect(walked).toEqual([]);
});
