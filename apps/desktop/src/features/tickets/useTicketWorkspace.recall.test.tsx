// @vitest-environment jsdom
// A ticket recalled from a place is checked once against the core. Only a
// missing ticket, or one whose Trash state no longer fits the scope, closes it,
// and only the latest recall may say so.
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { PlaceStore } from "@/app/navigation";
import type { Ticket } from "@/lib/api/client";
import { bridgeDefault } from "@/test/bridge-defaults";
import { deferred, settle, wrap } from "@/lib/workspace-reads/test-support";
import { ALL_TICKETS, type TicketsPlace } from "./tickets-place";
import { useTicketWorkspace } from "./useTicketWorkspace";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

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
