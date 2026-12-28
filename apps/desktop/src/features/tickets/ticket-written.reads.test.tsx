// @vitest-environment jsdom
// The shared Ticket write report (`useTicketChanged`) against the Ticket reads:
// the loaded List, the Open Ticket and the reads that follow a write.
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { PlaceStore } from "@/app/navigation";
import type { Ticket } from "@/lib/api/client";
import { bridgeDefault, unknownCommands } from "@/test/bridge-defaults";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { deferred } from "@/lib/workspace-reads/test-support";
import { TestReads } from "@/lib/workspace-reads/testing";
import { useReplaced } from "@/lib/workspace-reads";
import { followingFill, useTicket, useTicketChanged } from "./open-ticket";
import { progressSummary } from "./ticket-row";
import { useTicketWorkspace } from "./useTicketWorkspace";

const bridge = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", async () => ({
  invoke: (await import("@/test/ticket-row-fixtures")).withTicketRowFixtures(
    bridge.invoke,
  ),
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: bridge.listen }));

beforeEach(() => {
  bridge.listen.mockResolvedValue(() => {});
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
  expect(unknownCommands.splice(0)).toEqual([]);
});

const places = (): PlaceStore => {
  const saved = new Map<string, unknown>();
  return {
    recall: (kind, key) => saved.get(`${kind}:${key}`) as never,
    remember: (kind, key, place) => void saved.set(`${kind}:${key}`, place),
    forget: (kind, key) => void saved.delete(`${kind}:${key}`),
  };
};

const ticket = (n: number, extra: Record<string, unknown> = {}) => ({
  id: `t-${n}`,
  reference: `T-KQ${n}`,
  title: `Ticket ${n}`,
  body: "",
  status: "Todo",
  trashed: false,
  tags: [],
  project_id: null,
  plan_id: null,
  availability: "Ready",
  parent: null,
  children: [],
  duplicate_of: null,
  duplicates: [],
  prerequisites: [],
  ...extra,
});
const asTicket = (value: unknown) => value as Ticket;

const summary = (id: string, text: string) => ({
  activity_id: id,
  brief: { text, truncated: false },
  reported_at: "2026-12-18T00:00:00Z",
  updated_at: "2026-12-18T00:00:00Z",
  editing_agent: null,
  origin: null,
  supporting_document_id: null,
});
const pointer = (id: string) => ({
  activity_id: id,
  reported_at: "2026-12-18T00:00:00Z",
  editing_agent: null,
});

type Api = {
  workspace: ReturnType<typeof useTicketWorkspace>;
  changed: ReturnType<typeof useTicketChanged>;
  replaced: () => Promise<void>;
};

/** The List (rows by status/title and summary) and the Open Ticket of T-KQ1. */
function mount(signal = fakeChangeSignal()) {
  const api = {} as Api;
  function Host() {
    api.workspace = useTicketWorkspace(vi.fn(), vi.fn(), {
      places: places(),
      active: true,
    });
    api.changed = useTicketChanged();
    api.replaced = useReplaced();
    const open = useTicket("T-KQ1");
    return (
      <>
        <ul aria-label="rows">
          {api.workspace.tickets.map((row) => (
            <li key={row.id}>
              {row.reference}:{row.status}:
              {progressSummary(row)?.brief.text ?? "-"}
            </li>
          ))}
        </ul>
        <output aria-label="open">{open.value?.status ?? "none"}</output>
        <output aria-label="refresh-failure">
          {api.workspace.listFailure?.title ?? "none"}
        </output>
      </>
    );
  }
  render(
    <TestReads signal={signal}>
      <Host />
    </TestReads>,
  );
  return { api, signal };
}

const rows = () => screen.getByLabelText("rows").textContent;
const calls = (command: string) =>
  bridge.invoke.mock.calls.filter(([name]) => name === command).length;

type Store = {
  list: () => unknown;
  show: () => unknown;
};
/** Every list read waits for `hold` once it is set; others answer at once. */
function serve(store: Store) {
  const held: ReturnType<typeof deferred<unknown>>[] = [];
  let holding = false;
  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === "find_tickets_with_updates") {
      const answer = store.list();
      if (!holding) return answer;
      const hold = deferred<unknown>();
      held.push(hold);
      return hold.promise.then(() => answer);
    }
    if (command === "show_ticket") return store.show();
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });
  return {
    held,
    hold: (on: boolean) => {
      holding = on;
    },
  };
}

const listOf = (...items: { ticket: unknown; latest_update: unknown }[]) =>
  items;

test("a confirmed edit shows in the loaded row and the Open Ticket before the held read returns, and a pre-write answer released last cannot revert it", async () => {
  let current: Record<string, unknown> = ticket(1);
  const other = ticket(2);
  const server = serve({
    list: () =>
      listOf(
        { ticket: current, latest_update: null },
        { ticket: other, latest_update: null },
      ),
    show: () => current,
  });
  const { api, signal } = mount();
  await waitFor(() => expect(rows()).toBe("T-KQ1:Todo:-T-KQ2:Todo:-"));
  await waitFor(() =>
    expect(screen.getByLabelText("open").textContent).toBe("Todo"),
  );

  // A read begun before the write answers last, with the old Todo.
  const stale = deferred<unknown>();
  const todo = listOf(
    { ticket: current, latest_update: null },
    { ticket: other, latest_update: null },
  );
  bridge.invoke.mockImplementationOnce(async () => stale.promise);
  await act(async () => signal.change());

  current = { ...current, status: "Done" };
  server.hold(true);
  let reported!: Promise<void>;
  await act(async () => {
    reported = api.changed(asTicket(current));
  });
  expect(rows()).toBe("T-KQ1:Done:-T-KQ2:Todo:-");
  expect(screen.getByLabelText("open").textContent).toBe("Done");

  await act(async () => stale.resolve(todo));
  expect(rows()).toBe("T-KQ1:Done:-T-KQ2:Todo:-");
  expect(screen.getByLabelText("open").textContent).toBe("Done");

  await act(async () => {
    server.held.forEach((hold) => hold.resolve(undefined));
    await reported;
  });
  expect(rows()).toBe("T-KQ1:Done:-T-KQ2:Todo:-");
});

test("a row that no longer matches the status filter stays, updated in place, until the re-read removes it", async () => {
  const stored = [ticket(1), ticket(2)];
  const held = deferred<unknown>();
  let holding = false;
  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === "find_tickets_with_updates") {
      const { status } = (args as { filter: { status?: string } }).filter;
      const answer = stored
        .filter((item) => !status || item.status === status)
        .map((item) => ({ ticket: item, latest_update: null }));
      return holding ? held.promise.then(() => answer) : answer;
    }
    if (command === "show_ticket") return stored[0];
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });
  const { api } = mount();
  await waitFor(() => expect(rows()).toBe("T-KQ1:Todo:-T-KQ2:Todo:-"));
  await act(async () => api.workspace.setStatus("Todo"));
  await waitFor(() => expect(rows()).toBe("T-KQ1:Todo:-T-KQ2:Todo:-"));

  stored[0] = ticket(1, { status: "Done" });
  holding = true;
  let reported!: Promise<void>;
  await act(async () => {
    reported = api.changed(asTicket(stored[0]));
  });
  // Membership is left to the re-read: the row stays, already Done.
  expect(rows()).toBe("T-KQ1:Done:-T-KQ2:Todo:-");

  await act(async () => {
    held.resolve(undefined);
    await reported;
  });
  await waitFor(() => expect(rows()).toBe("T-KQ2:Todo:-"));
});

test("the progress summary survives only while the latest Activity ID is the same", async () => {
  let latest = summary("a-1", "Working on it");
  let row: Record<string, unknown> = ticket(1);
  serve({
    list: () => listOf({ ticket: row, latest_update: latest }),
    show: () => row,
  });
  const { api } = mount();
  await waitFor(() => expect(rows()).toBe("T-KQ1:Todo:Working on it"));

  // Same latest Activity: only the status changes, the summary stays.
  row = { ...row, status: "Done", latest_update: pointer("a-1") };
  await act(async () => {
    void api.changed(asTicket(row));
  });
  await waitFor(() => expect(rows()).toBe("T-KQ1:Done:Working on it"));

  // A newer Activity: the old summary is not shown against it.
  latest = summary("a-2", "Newer note");
  row = { ...row, latest_update: pointer("a-2") };
  const held = deferred<unknown>();
  bridge.invoke.mockImplementation(async (command: string) =>
    command === "find_tickets_with_updates"
      ? held.promise
      : command === "show_ticket"
        ? row
        : bridgeDefault(command),
  );
  await act(async () => {
    void api.changed(asTicket(row));
  });
  expect(rows()).toBe("T-KQ1:Done:-");
  await act(async () =>
    held.resolve(listOf({ ticket: row, latest_update: latest })),
  );
  await waitFor(() => expect(rows()).toBe("T-KQ1:Done:Newer note"));
});

test("unrelated rows, loaded pages and follow state stay when a Ticket is reported", async () => {
  const many = Array.from({ length: 60 }, (_, i) => ticket(i + 1));
  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === "find_tickets_with_updates") {
      const { offset } = (args as { filter: { offset: number } }).filter;
      return many
        .slice(offset, offset + 50)
        .map((item) => ({ ticket: item, latest_update: null }));
    }
    if (command === "show_ticket") return many[0];
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });
  const { api } = mount();
  await waitFor(() => expect(api.workspace.tickets.length).toBe(50));
  await act(async () => api.workspace.showMore());
  await waitFor(() => expect(api.workspace.tickets.length).toBe(60));

  // Held reads: the report must not depend on them.
  bridge.invoke.mockImplementation(() => new Promise(() => {}));
  await act(async () => {
    void api.changed(asTicket({ ...many[55], status: "Done" }), [
      followingFill("T-KQ56", true),
    ]);
  });
  expect(api.workspace.tickets.length).toBe(60);
  expect(
    api.workspace.tickets
      .filter((item) => item.status === "Done")
      .map((i) => i.reference),
  ).toEqual(["T-KQ56"]);
  expect(api.workspace.tickets[0]?.title).toBe("Ticket 1");
});

test("a write that returned nothing refreshes once and invents no Ticket", async () => {
  serve({
    list: () => listOf({ ticket: ticket(1), latest_update: null }),
    show: () => ticket(1),
  });
  const { api } = mount();
  await waitFor(() => expect(rows()).toBe("T-KQ1:Todo:-"));
  const before = calls("find_tickets_with_updates");
  await act(async () => {
    await api.changed();
  });
  expect(calls("find_tickets_with_updates")).toBe(before + 1);
  expect(rows()).toBe("T-KQ1:Todo:-");
});

test("one report is one refresh of the List and of the Open Ticket, and the next poll with no change adds none", async () => {
  serve({
    list: () => listOf({ ticket: ticket(1), latest_update: null }),
    show: () => ticket(1),
  });
  const { api } = mount();
  await waitFor(() => expect(rows()).toBe("T-KQ1:Todo:-"));
  const lists = calls("find_tickets_with_updates");
  const shows = calls("show_ticket");
  await act(async () => {
    await api.changed(asTicket({ ...ticket(1), status: "Done" }));
  });
  expect(calls("find_tickets_with_updates")).toBe(lists + 1);
  expect(calls("show_ticket")).toBe(shows + 1);
});

test("a failed refresh keeps the confirmed value and Retry reads again", async () => {
  let fail = false;
  let status = "Todo";
  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === "find_tickets_with_updates") {
      if (fail) throw new Error("database is busy");
      return listOf({ ticket: ticket(1, { status }), latest_update: null });
    }
    if (command === "show_ticket") return ticket(1, { status });
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });
  const { api } = mount();
  await waitFor(() => expect(rows()).toBe("T-KQ1:Todo:-"));
  fail = true;
  await act(async () => {
    await api.changed(asTicket(ticket(1, { status: "Done" })));
  });
  expect(rows()).toBe("T-KQ1:Done:-");
  expect(screen.getByLabelText("refresh-failure").textContent).not.toBe("none");
  fail = false;
  status = "Done";
  await act(async () => {
    await api.workspace.retryList?.();
  });
  await waitFor(() =>
    expect(screen.getByLabelText("refresh-failure").textContent).toBe("none"),
  );
  expect(rows()).toBe("T-KQ1:Done:-");
});

test("replacing the Workspace discards the old rows and rejects a late answer from the old one", async () => {
  const old = deferred<unknown>();
  let replacement = false;
  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === "find_tickets_with_updates")
      return replacement
        ? listOf({ ticket: ticket(9), latest_update: null })
        : listOf({ ticket: ticket(1), latest_update: null });
    if (command === "show_ticket") return ticket(1);
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });
  const { api, signal } = mount();
  await waitFor(() => expect(rows()).toBe("T-KQ1:Todo:-"));
  bridge.invoke.mockImplementationOnce(async () => old.promise);
  await act(async () => signal.change());
  replacement = true;
  await act(async () => {
    await api.replaced();
  });
  await waitFor(() => expect(rows()).toBe("T-KQ9:Todo:-"));
  await act(async () =>
    old.resolve(listOf({ ticket: ticket(1), latest_update: null })),
  );
  expect(rows()).toBe("T-KQ9:Todo:-");
});
