// @vitest-environment jsdom
import { Profiler, useState } from "react";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { preloadAllLazyViews } from "@/app/lazy-view";
import type { Project, Ticket } from "@/lib/api/client";
import type { Entry } from "@/lib/api/inbox";
import type { PlanChoice } from "./ticket-actions-support";
import { TicketList } from "./TicketList";
import { InboxAttentionContext } from "./use-inbox-attention";
import type { RowScope } from "./ticket-row";
import type { ChangeSignal } from "@/lib/workspace-reads";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { deferred } from "@/lib/workspace-reads/test-support";
import { TestReads } from "@/lib/workspace-reads/testing";
import { createComponentDrawCounter } from "@/test/component-draws";
import { ticketAgentFixtures } from "@/features/chats/ticket-agent-fixtures";
import {
  ChatFeatureContext,
  NO_CHAT_OVERVIEW,
} from "@/features/chats/use-chats";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
const rowDraws = vi.hoisted(() => [] as string[]);
beforeAll(async () => {
  await preloadAllLazyViews();
});
vi.mock("@tauri-apps/api/core", () => bridge);
vi.mock("./TicketContextTarget", async (original) => {
  const actual = await original<typeof import("./TicketContextTarget")>();
  return {
    ...actual,
    TicketContextTarget: (
      props: Parameters<typeof actual.TicketContextTarget>[0],
    ) => {
      rowDraws.push(props.ticket.reference);
      return actual.TicketContextTarget(props);
    },
  };
});
afterEach(() => {
  cleanup();
  rowDraws.length = 0;
  bridge.invoke.mockReset();
});

const ticket = (overrides: Partial<Ticket> = {}): Ticket => ({
  id: "1",
  trashed: false,
  reference: "T-KQ1",
  title: "First ticket",
  status: "Todo",
  body: "",
  tags: [],
  project_id: null,
  plan_id: null,
  availability: "Ready",
  parent: null,
  children: [],
  duplicate_of: null,
  duplicates: [],
  prerequisites: [],
  ...overrides,
});
const scope: RowScope = {
  showPlan: true,
  showProject: true,
  plans: [{ id: "e1", name: "Launch" }],
  projects: [{ id: "p1", name: "Website" }],
};
function renderList(tickets: Ticket[], props = {}, signal?: ChangeSignal) {
  return render(
    <TestReads {...(signal && { signal })}>
      <TicketList
        tickets={tickets}
        selected={null}
        onOpen={vi.fn()}
        bulkSelection={[]}
        onToggle={vi.fn()}
        selectable
        scope={scope}
        {...props}
      />
    </TestReads>,
  );
}
const prerequisite = (reference: string, status: string) => ({
  reference,
  title: reference,
  status,
  trashed: false,
  // The core says which statuses still block; only Done does.
  unresolved: status !== "Done",
});

test("marks only tickets with unread, undeleted updates", () => {
  const tickets = [
    ticket(),
    ticket({ id: "2", reference: "T-KQ2", title: "Read update" }),
    ticket({ id: "3", reference: "T-KQ3", title: "Deleted update" }),
  ];
  const entries: Entry[] = tickets.map(({ reference, title }, index) => ({
    id: index + 1,
    reference,
    title,
    kind: "activity",
    from_value: "",
    to_value: "Review finished",
    timestamp: "2026-11-28T12:00:00Z",
    editing_agent: "reviewer",
    read: index === 1,
    deleted: index === 2,
  }));
  render(
    <TestReads>
      <InboxAttentionContext.Provider
        value={{
          entries,
          statuses: new Map(),
          reminders: new Map(),
          latestStatusChanges: new Map(),
          waitingChats: [],
          chats: [],
          needsCount: 1,
          loading: false,
          error: null,
          reload: vi.fn(),
        }}
      >
        <TicketList
          tickets={tickets}
          selected={null}
          onOpen={vi.fn()}
          onToggle={vi.fn()}
          selectable
          bulkSelection={[]}
          scope={scope}
        />
      </InboxAttentionContext.Provider>
    </TestReads>,
  );

  const first = screen.getByRole("button", { name: /First ticket/ });
  expect(screen.getByRole("img", { name: "Unread update" })).toBe(
    within(first).getByRole("img", { name: "Unread update" }),
  );
});

test("opens a worker from the List state and keeps the ticket opening action", async () => {
  const user = userEvent.setup();
  const open = vi.fn();
  const requestChat = vi.fn();
  const agents = ticketAgentFixtures().two;
  render(
    <TestReads>
      <ChatFeatureContext
        value={{
          overview: { ...NO_CHAT_OVERVIEW, ticket_agents: [["1", agents]] },
          revision: 1,
          openRequest: null,
          chatRequest: null,
          requestChat,
        }}
      >
        <TicketList
          tickets={[ticket()]}
          selected={null}
          onOpen={open}
          bulkSelection={[]}
          onToggle={vi.fn()}
          selectable={false}
          scope={scope}
        />
      </ChatFeatureContext>
    </TestReads>,
  );

  const row = screen.getByRole("button", { name: /First ticket/ });
  row.focus();
  await user.keyboard("{Enter}");
  expect(open).toHaveBeenCalledWith("T-KQ1");
  const state = screen.getByRole("button", { name: "Working on T-KQ1" });
  state.focus();
  await user.keyboard("{Enter}");
  const subAgent = screen.getByRole("menuitem", {
    name: /Check limiter test coverage/,
  });
  await user.keyboard("{Escape}");
  expect(document.activeElement).toBe(state);
  await user.keyboard("{Enter}");
  expect(subAgent).toBeTruthy();
  await user.click(
    screen.getByRole("menuitem", {
      name: /Check limiter test coverage/,
    }),
  );
  expect(requestChat).toHaveBeenCalledWith({
    kind: "open",
    chatId: "c-limiter",
    subAgent: "sa-tests",
    from: "T-KQ1",
    retention: "active",
  });
});

test.each([null, "T-KQ1"])(
  "a live worker keeps the source warning visible (selected: %s)",
  (selected) => {
    const unavailable = ticket({
      source: {
        provider: "github",
        provider_name: "GitHub",
        place: "acme/api",
        number: "#98",
        id: "42",
        locator: "acme/api#98",
        display: "acme/api#98",
        url: "https://github.com/acme/api/issues/98",
        origin: "imported",
        ownership: "external",
        state: { category: "open", name: "Open" },
        closure_unrecognized: false,
        last_refreshed_at: "2026-11-30T00:00:00Z",
        last_attempt_at: "2026-11-30T00:00:00Z",
        last_error: null,
        content_locked: true,
        status_locked: false,
        duplicate_target: null,
        status_choices: ["Todo", "In progress", "In review"],
        unavailable: {
          code: "unavailable",
          message: "Source temporarily offline",
          since: "2026-11-30T00:00:00Z",
        },
      },
    });
    render(
      <TestReads>
        <ChatFeatureContext
          value={{
            overview: {
              ...NO_CHAT_OVERVIEW,
              ticket_agents: [["1", ticketAgentFixtures().two]],
            },
            revision: 1,
            openRequest: null,
            chatRequest: null,
            requestChat: vi.fn(),
          }}
        >
          <TicketList
            tickets={[unavailable]}
            selected={selected}
            onOpen={vi.fn()}
            bulkSelection={[]}
            onToggle={vi.fn()}
            selectable={false}
            scope={scope}
          />
        </ChatFeatureContext>
      </TestReads>,
    );
    expect(
      screen.getByRole("button", { name: "Working on T-KQ1" }),
    ).toBeTruthy();
    expect(screen.getByText("Source unavailable")).toBeTruthy();
  },
);

test.each([null, "T-KQ1"])(
  "ticket rows show both pull request attention reasons on keyboard focus (selected: %s)",
  async (selected) => {
    const until = new Date(Date.now() + 60_000).toISOString();
    bridge.invoke.mockImplementation((command) =>
      command === "ticket_pull_request_attention"
        ? [
            {
              reference: "T-KQ2",
              checks_failed_until: [until],
              changes_requested_until: [until, until],
            },
          ]
        : [],
    );
    const user = userEvent.setup();
    renderList(
      [
        ticket(),
        ticket({ id: "2", reference: "T-KQ2", title: "Linked review" }),
      ],
      { selected },
    );
    const description =
      "Checks failed on 1 pull request. Changes requested on 2 pull requests.";
    const first = screen.getByRole("button", { name: /First ticket/ });
    const affected = await screen.findByRole("button", {
      name: /Linked review/,
      description,
    });
    expect(affected.tabIndex).toBe(-1);

    await user.tab();
    expect(document.activeElement).toBe(first);
    await user.keyboard("j");
    expect(document.activeElement).toBe(affected);
    expect((await screen.findByRole("tooltip")).textContent).toBe(description);
    expect(affected.tabIndex).toBe(0);
    expect(first.tabIndex).toBe(-1);
    await user.keyboard("[Escape]");
    expect(screen.queryByRole("tooltip")).toBeNull();
    expect(document.activeElement).toBe(affected);
  },
);

test.each([
  { restore: "visibility only", outcome: "revoked" },
  { restore: "visibility before focus", outcome: "rejected" },
  { restore: "focus before visibility", outcome: "authorized" },
] as const)(
  "revalidates List pull request flags on restore ($restore, $outcome)",
  async ({ restore, outcome }) => {
    const visible = vi
      .spyOn(document, "visibilityState", "get")
      .mockReturnValue("visible");
    const until = new Date(Date.now() + 60_000).toISOString();
    const privateFlag = [
      {
        reference: "T-KQ1",
        checks_failed_until: [until],
        changes_requested_until: [],
      },
    ];
    const staleRead = deferred<typeof privateFlag>();
    const restoredRead = deferred<typeof privateFlag>();
    let response: typeof privateFlag | Promise<typeof privateFlag> =
      privateFlag;
    const readAttention = vi.fn(() => response);
    bridge.invoke.mockImplementation((command) =>
      command === "ticket_pull_request_attention" ? readAttention() : [],
    );
    const flag = {
      name: /First ticket/,
      description: "Checks failed on 1 pull request.",
    };
    const focus = () =>
      act(() => void window.dispatchEvent(new Event("focus")));
    const show = (visibility: DocumentVisibilityState) => {
      visible.mockReturnValue(visibility);
      act(() => void document.dispatchEvent(new Event("visibilitychange")));
    };
    try {
      const signal = fakeChangeSignal();
      renderList([ticket()], {}, signal);
      expect(await screen.findByRole("button", flag)).toBeTruthy();
      // Leave a background read in flight while the last verified flag is shown.
      response = staleRead.promise;
      readAttention.mockClear();
      act(() => signal.change());
      expect(readAttention).toHaveBeenCalled();
      expect(screen.getByRole("button", flag)).toBeTruthy();
      show("hidden");
      expect(screen.queryByRole("button", flag)).toBeNull();

      if (restore === "focus before visibility") focus();
      response = restoredRead.promise;
      readAttention.mockClear();
      show("visible");
      expect(screen.queryByRole("button", flag)).toBeNull();
      if (restore === "visibility before focus") focus();
      expect(screen.queryByRole("button", flag)).toBeNull();
      expect(readAttention).toHaveBeenCalled();

      await act(async () => staleRead.resolve(privateFlag));
      expect(screen.queryByRole("button", flag)).toBeNull();
      await act(async () => {
        if (outcome === "rejected") restoredRead.reject(new Error("Offline"));
        else restoredRead.resolve(outcome === "authorized" ? privateFlag : []);
      });
      if (outcome === "authorized") {
        expect(screen.getByRole("button", flag)).toBeTruthy();
      } else {
        expect(screen.queryByRole("button", flag)).toBeNull();
      }
    } finally {
      visible.mockRestore();
    }
  },
);

test("names an unfinished prerequisite on a blocked Todo ticket", () => {
  renderList([
    ticket({
      availability: "Blocked",
      prerequisites: [
        prerequisite("T-KQ2", "In progress"),
        prerequisite("T-KQ3", "Todo"),
        prerequisite("T-KQ4", "Done"),
      ],
    }),
  ]);
  expect(screen.getByText("Blocked by 2 tickets")).toBeTruthy();
});

test("a ready ticket has no redundant state word", () => {
  renderList([ticket({ prerequisites: [prerequisite("T-KQ2", "Done")] })]);
  expect(screen.queryByText("Ready")).toBeNull();
  expect(screen.queryByText(/Blocked/)).toBeNull();
});

test("names each non-Todo status through its glyph", () => {
  renderList(
    ["In progress", "In review", "Done", "Canceled", "Duplicate"].map(
      (status, index) => ({
        ...ticket({ status, availability: null }),
        id: String(index),
        reference: `T-KQ${index + 1}`,
      }),
    ),
  );
  expect(screen.queryByText("Ready")).toBeNull();
  expect(screen.queryByText(/Blocked/)).toBeNull();
  expect(screen.getByRole("img", { name: "In review" })).toBeTruthy();
});

test("names the canonical ticket of a duplicate", () => {
  renderList([ticket({ status: "Duplicate", duplicate_of: "T-KQ9" })]);
  expect(screen.getByText("Duplicate of T-KQ9")).toBeTruthy();
});

test("shows one context item and tags as pills", () => {
  renderList([
    ticket({
      parent: { reference: "T-KQ7", title: "Parent", trashed: false },
      plan_id: "e1",
      tags: ["ui", "bug"],
    }),
    ticket({ id: "2", reference: "T-KQ2", plan_id: "e1", project_id: "p1" }),
  ]);
  expect(screen.getByText("Subticket of T-KQ7")).toBeTruthy();
  expect(screen.getAllByText("Launch")).toHaveLength(1);
  expect(screen.queryByText("Website")).toBeNull();
  expect(screen.getByText("ui")).toBeTruthy();
  expect(screen.queryByText("bug")).toBeNull();
  expect(screen.getByText("+1")).toBeTruthy();
});

test("omits the project already in scope", () => {
  renderList([ticket({ project_id: "p1" })], {
    scope: { ...scope, showProject: false },
  });
  expect(screen.queryByText("Website")).toBeNull();
});

test("names the status icon and toggles selection", () => {
  const onToggle = vi.fn();
  renderList([ticket({ status: "In review", availability: null })], {
    onToggle,
    bulkSelection: ["T-KQ1"],
  });
  expect(screen.getByRole("img", { name: "In review" })).toBeTruthy();
  const box = screen.getByRole("checkbox", { name: "Select T-KQ1" });
  expect((box as HTMLInputElement).checked).toBe(true);
  fireEvent.click(box);
  expect(onToggle).toHaveBeenCalledWith("T-KQ1");
});

const counts = {
  total: 0,
  todo: 0,
  in_progress: 0,
  in_review: 0,
  done: 0,
  canceled: 0,
  duplicate: 0,
};
const inStatus = (id: number, status: string) =>
  ticket({
    id: String(id),
    reference: `T-KQ${id}`,
    title: `Ticket ${id}`,
    status,
    availability: null,
  });

test("groups rows in workflow order with whole-result counts and an Add action each", () => {
  const onAdd = vi.fn();
  renderList(
    [inStatus(4, "In progress"), inStatus(3, "Todo"), inStatus(2, "Done")],
    {
      grouping: {
        counts: { ...counts, in_progress: 1, todo: 9, done: 1 },
        onAdd,
      },
    },
  );
  const headings = screen.getAllByRole("heading", { level: 2 });
  expect(headings.map((item) => item.textContent)).toEqual([
    "In progress",
    "Todo",
    "Done",
  ]);
  // The header counts the whole group, never the part shown (list R-09).
  expect(screen.getByText("9")).toBeTruthy();
  expect(screen.queryByText("1 of 9")).toBeNull();
  // A group header already names the status, so its rows do not repeat it.
  expect(screen.queryByText("In progress", { selector: "span" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Add Todo ticket" }));
  expect(onAdd).toHaveBeenCalledWith("Todo", expect.any(HTMLButtonElement));
});

test("a Duplicate group's Add action names the review it opens and hands over its status", () => {
  const onAdd = vi.fn();
  renderList([inStatus(5, "Duplicate")], {
    grouping: { counts: { ...counts, duplicate: 1 }, onAdd },
  });
  fireEvent.click(
    screen.getByRole("button", { name: "Mark a ticket as duplicate…" }),
  );
  expect(onAdd).toHaveBeenCalledWith(
    "Duplicate",
    expect.any(HTMLButtonElement),
  );
});

test("moves keyboard focus across group boundaries and omits empty groups", () => {
  renderList([inStatus(4, "In progress"), inStatus(3, "Done")], {
    grouping: {
      counts: { ...counts, in_progress: 1, done: 1 },
      onAdd: vi.fn(),
    },
  });
  expect(screen.queryByRole("heading", { name: "Todo" })).toBeNull();
  const first = screen.getByRole("button", { name: /Ticket 4/ });
  first.focus();
  fireEvent.keyDown(first, { key: "ArrowDown" });
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: /Ticket 3/ }),
  );
});

test("a flat list has no group headers and names each status", () => {
  renderList([inStatus(4, "In progress")]);
  expect(screen.queryByRole("heading", { level: 2 })).toBeNull();
  expect(screen.getByRole("img", { name: "In progress" })).toBeTruthy();
});

const shownAge = (container: HTMLElement) =>
  container.querySelector('.ticket-row-time [aria-hidden="true"]')?.textContent;

test("a Trash row shows only the compact age; the full age stays for screen readers", () => {
  const when = new Date(Date.now() - 9 * 60_000).toISOString();
  const { container } = renderList(
    [ticket({ trashed: true, updated_at: when })],
    { trashView: true },
  );
  expect(shownAge(container)).toBe("9m");
  expect(screen.getByText("Trashed 9 min ago")).toBeTruthy();
});

test("a trashed row outside the Trash ledger still says Trashed", () => {
  const when = new Date(Date.now() - 9 * 60_000).toISOString();
  const trashed = ticket({ trashed: true, updated_at: when });
  // Held in All tickets after Move to Trash.
  expect(shownAge(renderList([trashed]).container)).toBe("Trashed 9m");
  cleanup();
  // The Trash navigator's time column fits the word.
  const navigator = renderList([trashed], {
    trashView: true,
    selected: "T-KQ1",
  });
  expect(shownAge(navigator.container)).toBe("Trashed 9m");
});

test("rows end with the core update time, never a progress excerpt or a lone no-update note", () => {
  const when = new Date(Date.now() - 3 * 60 * 60_000).toISOString();
  renderList([
    ticket({ id: "updated", reference: "T-KQ1", updated_at: when }),
    ticket({
      id: "reported",
      reference: "T-KQ2",
      status: "In progress",
      updated_at: when,
      progress_summary: {
        activity_id: "n1",
        brief: { text: "Verified the fix", truncated: false },
        reported_at: when,
        updated_at: when,
        editing_agent: "agent",
        supporting_document_id: null,
      },
    }),
    ticket({
      id: "unreported",
      reference: "T-KQ3",
      status: "In review",
      updated_at: when,
      progress_summary: null,
    }),
  ]);
  expect(screen.getAllByText(/Updated 3 h ago/)).toHaveLength(3);
  expect(screen.queryByText("Verified the fix")).toBeNull();
  expect(screen.queryByText("No update reported")).toBeNull();
  expect(screen.queryByText("Update unavailable")).toBeNull();
});

test("a Plan and a project carry different icons", () => {
  const { container } = renderList([
    ticket({ id: "1", reference: "T-KQ1", plan_id: "e1" }),
    ticket({ id: "2", reference: "T-KQ2", project_id: "p1" }),
  ]);
  const icon = (name: string) =>
    screen.getByText(name).closest(".ticket-row-context")?.querySelector("svg")
      ?.innerHTML;
  expect(icon("Launch")).toBeTruthy();
  expect(icon("Website")).not.toBe(icon("Launch"));
  expect(container.querySelectorAll(".ticket-row-context svg")).toHaveLength(2);
});

test("a filtered Todo list omits redundant Ready words", () => {
  renderList([ticket({ availability: "Ready" })], { singleStatus: true });
  expect(screen.queryByText("Ready")).toBeNull();
});

test("the Ready view drops the group header and the Ready dot", () => {
  renderList([ticket({ availability: "Ready" })], {
    singleStatus: true,
    readyView: true,
    grouping: { counts: { ...counts, todo: 1 }, onAdd: vi.fn() },
  });
  expect(screen.queryByRole("heading", { level: 2 })).toBeNull();
  expect(screen.queryByText("Ready")).toBeNull();
  expect(screen.getByRole("button", { name: /First ticket/ })).toBeTruthy();
});

test("a single-status view still shows that a ticket is blocked", () => {
  renderList(
    [
      ticket({
        availability: "Blocked",
        prerequisites: [prerequisite("T-KQ9", "Todo")],
      }),
    ],
    { singleStatus: true },
  );
  expect(screen.getByText("Blocked by T-KQ9")).toBeTruthy();
});

test("one line rows retain context and tags for container collapse", () => {
  renderList(
    [
      ticket({
        tags: ["checkout"],
        plan_id: "e1",
        updated_at: "2026-01-01T00:00:00Z",
      }),
    ],
    { simple: true },
  );
  expect(screen.getByText("T-KQ1")).toBeTruthy();
  expect(screen.getByText("First ticket")).toBeTruthy();
  expect(screen.queryByText("Ready")).toBeNull();
  expect(screen.getByText(/Updated/)).toBeTruthy();
  expect(screen.getByText("checkout")).toBeTruthy();
  expect(screen.getByText("Launch")).toBeTruthy();
});

test("detailed rows show tags and context", () => {
  renderList([ticket({ tags: ["checkout"], plan_id: "e1" })], {
    simple: false,
  });
  expect(screen.getByText("checkout")).toBeTruthy();
  expect(screen.getAllByText("Launch")).toHaveLength(2);
});

test("a blocked row's state carries its full name even when the lane collapses", () => {
  renderList([
    ticket({
      availability: "Blocked",
      prerequisites: [prerequisite("T-KQ9", "Todo")],
    }),
  ]);
  expect(screen.getByLabelText("Blocked by T-KQ9")).toBeTruthy();
});

test("the Ready view leaves out the per-row Ready dot, simple rows too", () => {
  renderList([ticket({})], { simple: true, readyView: true });
  expect(screen.queryByText("Ready")).toBeNull();
});

test("a one line row names blockers without repeating Ready", () => {
  renderList(
    [
      ticket({}),
      ticket({
        id: "t2",
        reference: "T-KQ2",
        title: "Second ticket",
        availability: "Blocked",
        prerequisites: [prerequisite("T-KQ9", "Todo")],
      }),
    ],
    { simple: true },
  );
  expect(screen.getByRole("button", { name: /First ticket/ })).toBeTruthy();
  expect(
    screen.getByRole("button", { name: /Second ticket.*Blocked/ }),
  ).toBeTruthy();
});

test("the list is one Tab stop and arrows, J/K, Home and End move within it", () => {
  // list R-08: every row used to be its own Tab stop.
  const onOpen = vi.fn();
  const onToggle = vi.fn();
  const onSelectMany = vi.fn();
  renderList(
    [1, 2, 3].map((n) =>
      ticket({ id: String(n), reference: `T-KQ${n}`, title: `Ticket ${n}` }),
    ),
    { selected: "T-KQ2", onOpen, onToggle, onSelectMany },
  );
  const rows = () =>
    Array.from(document.querySelectorAll<HTMLButtonElement>(".ticket-row"));
  const stops = () => rows().filter((row) => row.tabIndex === 0);
  // The open ticket holds the stop until another row takes focus.
  expect(stops()).toEqual([rows()[1]]);
  rows()[1]!.focus();
  fireEvent.keyDown(rows()[1]!, { key: "ArrowDown" });
  expect(document.activeElement).toBe(rows()[2]);
  expect(stops()).toEqual([rows()[2]]);
  fireEvent.keyDown(rows()[2]!, { key: " " });
  expect(onToggle).toHaveBeenCalledExactlyOnceWith("T-KQ3");
  expect(rows()[2]?.getAttribute("aria-pressed")).toBe("false");
  expect(rows()[1]?.getAttribute("aria-pressed")).toBe("true");
  fireEvent.keyDown(rows()[2]!, { key: "k" });
  expect(document.activeElement).toBe(rows()[1]);
  fireEvent.keyDown(rows()[1]!, { key: "Home" });
  expect(document.activeElement).toBe(rows()[0]);
  fireEvent.keyDown(rows()[0]!, { key: "End" });
  expect(document.activeElement).toBe(rows()[2]);
  expect(stops()).toHaveLength(1);
  fireEvent.keyDown(rows()[2]!, { key: "ArrowUp", shiftKey: true });
  expect(document.activeElement).toBe(rows()[1]);
  expect(stops()).toEqual([rows()[1]]);
  expect(onSelectMany).toHaveBeenCalledExactlyOnceWith(["T-KQ2", "T-KQ3"]);
  // Beside an open ticket the arrows and J/K open the next one; Home and End do not.
  expect(onOpen.mock.calls).toEqual([["T-KQ3"], ["T-KQ2"]]);
  fireEvent.keyDown(rows()[1]!, { key: "Enter" });
  expect(onOpen).toHaveBeenCalledTimes(3);
  expect(onOpen).toHaveBeenLastCalledWith("T-KQ2");
});

test("focus-only arrows move the Tab stop without rebuilding the list", async () => {
  const user = userEvent.setup();
  const onOpen = vi.fn();
  const rowAction = vi.fn(() => null);
  const { container } = renderList(
    [1, 2, 3].map((n) =>
      ticket({ id: String(n), reference: `T-KQ${n}`, title: `Ticket ${n}` }),
    ),
    { rowAction, onOpen },
  );
  const first = screen.getByRole("button", { name: /Ticket 1/ });
  const second = screen.getByRole("button", { name: /Ticket 2/ });
  const stops = () => [
    ...container.querySelectorAll('.ticket-row[tabindex="0"]'),
  ];

  await user.tab();
  expect(document.activeElement).toBe(first);
  rowAction.mockClear();
  await user.keyboard("{ArrowDown}");
  expect(document.activeElement).toBe(second);
  expect(stops()).toEqual([second]);
  await user.keyboard("{ArrowUp}");
  expect(document.activeElement).toBe(first);
  expect(stops()).toEqual([first]);
  expect(onOpen).not.toHaveBeenCalled();
  expect(rowAction).not.toHaveBeenCalled();
});

test("closing Done and filtering restore the one row in the Tab order", async () => {
  const user = userEvent.setup();
  const active = inStatus(1, "In progress");
  const open = inStatus(2, "Todo");
  const done = inStatus(3, "Done");
  const tickets = [active, open, done];
  const view = (tickets: Ticket[], doneOpen: boolean, scopeKey = "all") => (
    <TestReads>
      <TicketList
        tickets={tickets}
        scopeKey={scopeKey}
        grouping={{
          counts: { ...counts, in_progress: 1, todo: 1, done: 1 },
          done: { open: doneOpen, onOpenChange: () => {} },
        }}
        selected={open.reference}
        onOpen={vi.fn()}
        bulkSelection={[]}
        onToggle={vi.fn()}
        selectable
        scope={scope}
      />
    </TestReads>
  );
  const { container, rerender } = render(view(tickets, true));
  const stops = () =>
    [
      ...container.querySelectorAll<HTMLElement>('.ticket-row[tabindex="0"]'),
    ].map((row) => row.dataset.ticketReference);

  await user.tab();
  await user.keyboard("{End}");
  expect(stops()).toEqual([done.reference]);

  rerender(view(tickets, false));
  expect(stops()).toEqual([open.reference]);

  rerender(view([active], false, "filtered"));
  expect(stops()).toEqual([active.reference]);
});

test("a grouped Todo list says Ready once in its header and flags only Blocked rows", () => {
  renderList(
    [
      ticket(),
      ticket({
        id: "2",
        reference: "T-KQ2",
        availability: "Blocked",
        prerequisites: [prerequisite("T-KQ9", "Todo")],
      }),
    ],
    { grouping: { counts: { ...counts, todo: 2 } } },
  );
  expect(screen.getByText("· 1 ready")).toBeTruthy();
  expect(screen.queryByText("Ready")).toBeNull();
  expect(screen.getByText("Blocked by T-KQ9")).toBeTruthy();
});

test("the open Ticket's row that the list dropped follows the Ticket's own read", async () => {
  const listed = ticket({
    status: "In progress",
    updated_at: "2026-01-01T00:00:00Z",
  });
  const other = ticket({ id: "2", reference: "T-KQ2", status: "In progress" });
  // The Ticket moved to In review; its read has the new copy.
  bridge.invoke.mockResolvedValue({
    ...listed,
    status: "In review",
    updated_at: "2026-01-02T00:00:00Z",
  });
  const view = (tickets: Ticket[]) => (
    <TestReads>
      <TicketList
        tickets={tickets}
        selected="T-KQ1"
        onOpen={vi.fn()}
        bulkSelection={[]}
        onToggle={vi.fn()}
        selectable
        scope={scope}
      />
    </TestReads>
  );
  const { rerender } = render(view([listed, other]));
  rerender(view([other]));
  expect(await screen.findByRole("img", { name: "In review" })).toBeTruthy();
});

test("the list sizes its reference column to its longest reference", () => {
  const { container } = renderList([
    ticket({ id: "1", reference: "T-KQ1" }),
    ticket({ id: "2", reference: "T-VT1000" }),
  ]);
  const rows = container.querySelector<HTMLElement>(".ticket-rows");
  expect(rows?.style.getPropertyValue("--reference-chars")).toBe("8");
});

test("a row held after the list dropped it still has room for its reference", () => {
  const view = (tickets: Ticket[]) => (
    <TestReads>
      <TicketList
        tickets={tickets}
        selected={null}
        onOpen={vi.fn()}
        bulkSelection={["T-VT1000"]}
        onToggle={vi.fn()}
        selectable
        scope={scope}
      />
    </TestReads>
  );
  const short = ticket({ id: "1", reference: "T-VT999" });
  const long = ticket({ id: "2", reference: "T-VT1000" });
  const { container, rerender } = render(view([short, long]));
  // A bulk edit moved the selected ticket out of the view; its row stays.
  rerender(view([short]));
  expect(
    container.querySelector('[data-ticket-reference="T-VT1000"]'),
  ).toBeTruthy();
  const rows = container.querySelector<HTMLElement>(".ticket-rows");
  expect(rows?.style.getPropertyValue("--reference-chars")).toBe("8");
});

test("the tag count reveals hidden tags in appearance order and Escape keeps focus", async () => {
  bridge.invoke.mockImplementation(async (command) => {
    if (command !== "ticket_tag_vocabulary") return [];
    return {
      groups: [{ id: "g1", name: "Type" }],
      tags: [
        { id: "1", name: "backend", group_id: null },
        { id: "2", name: "design", group_id: "g1", color: "purple" },
        { id: "3", name: "urgent", group_id: null, color: "red" },
      ],
      read_only: false,
    };
  });
  renderList([ticket({ tags: ["backend", "design", "urgent"] })]);

  expect(await screen.findByRole("img", { name: "Type: design" })).toBeTruthy();
  const more = screen.getByRole("button", { name: "Show 2 more tags" });
  fireEvent.focus(more);
  const disclosure = screen.getByRole("dialog", { name: "More tags" });
  expect(
    Array.from(disclosure.querySelectorAll("li")).map(
      (item) => item.textContent,
    ),
  ).toEqual(["urgent", "backend"]);
  more.focus();
  fireEvent.keyDown(more, { key: "Escape" });
  expect(screen.queryByRole("dialog", { name: "More tags" })).toBeNull();
  expect(document.activeElement).toBe(more);
  fireEvent.click(more);
  expect(screen.getByRole("dialog", { name: "More tags" })).toBeTruthy();
});

test("a ticket type discloses its description without opening the ticket", async () => {
  const type = { id: "bug", name: "Bug", icon: "bug", color: "red" } as const;
  bridge.invoke.mockImplementation(async (command) => {
    if (command === "workflow_setup") {
      return {
        ticket_types: [
          {
            ...type,
            about: "A broken behavior",
            description: "Starting description",
            agent_id: null,
            instructions: "",
          },
        ],
      };
    }
    return { groups: [], tags: [], read_only: false };
  });
  const onOpen = vi.fn();
  const user = userEvent.setup();
  renderList(
    [ticket({ title: "CSV splits multiline titles", ticket_type: type })],
    {
      onOpen,
    },
  );

  const mark = await screen.findByRole("button", { name: "Ticket type, Bug" });
  expect(mark.textContent).toBe("");
  await user.tab();
  await user.tab();
  expect(document.activeElement).toBe(mark);
  await user.keyboard("{Enter}");
  expect((await screen.findByRole("tooltip")).textContent).toContain(
    "A broken behavior",
  );
  expect(onOpen).not.toHaveBeenCalled();
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("tooltip")).toBeNull();
});

test("a compact tag icon discloses its name and description without opening its ticket", async () => {
  bridge.invoke.mockResolvedValue({
    groups: [{ id: "type", name: "Type" }],
    tags: [
      {
        id: "bug",
        group_id: "type",
        name: "bug",
        description: "A broken behavior",
        icon: { kind: "builtin", glyph: "bug" },
      },
      {
        id: "urgent",
        group_id: null,
        name: "urgent",
        icon: { kind: "builtin", glyph: "bug" },
      },
    ],
    read_only: false,
  });
  const onOpen = vi.fn();
  renderList([ticket({ tags: ["bug", "urgent"] })], { onOpen });
  const primary = await screen.findByRole("button", {
    name: "Ticket type, bug",
  });
  expect(primary.textContent).toBe("");
  expect(screen.getByRole("button", { name: "urgent" }).textContent).toBe("");
  fireEvent.click(primary);
  expect((await screen.findByRole("tooltip")).textContent).toContain(
    "A broken behavior",
  );
  expect(onOpen).not.toHaveBeenCalled();
  fireEvent.keyDown(primary, { key: "Escape" });
  expect(screen.queryByRole("tooltip")).toBeNull();
});

test("the navigator keeps all tag icons in order and discloses tag details on keyboard focus", async () => {
  const glyph = { kind: "builtin", glyph: "bug" };
  bridge.invoke.mockResolvedValue({
    groups: [
      { id: "type", name: "Type" },
      { id: "area", name: "Area" },
    ],
    tags: [
      {
        id: "bug",
        name: "bug",
        group_id: "type",
        description: "A broken behavior",
      },
      { id: "code", name: "code", group_id: "area", icon: glyph },
      { id: "alpha", name: "alpha", group_id: null, icon: glyph },
      {
        id: "urgent",
        name: "urgent",
        group_id: null,
        color: "red",
        icon: glyph,
      },
    ],
    read_only: false,
  });
  const onOpen = vi.fn();
  const { container } = renderList(
    [ticket({ tags: ["alpha", "bug", "code", "urgent"] })],
    { selected: "T-KQ1", onOpen },
  );
  const pill = await screen.findByRole("img", { name: "Type: bug" });
  const area = screen.getByRole("button", { name: "Area: code" });
  const urgent = screen.getByRole("button", { name: "urgent" });
  const alpha = screen.getByRole("button", { name: "alpha" });
  const caption = container.querySelector(".ticket-navigator-caption");
  expect(Array.from(caption?.querySelectorAll("button") ?? [])).toEqual([
    area,
    urgent,
    alpha,
  ]);
  expect(area.parentElement?.closest("button")).toBeNull();
  expect(pill.tabIndex).toBe(0);
  fireEvent.keyDown(area, { key: "Tab", shiftKey: true });
  fireEvent.focus(pill);
  expect((await screen.findByRole("tooltip")).textContent).toContain(
    "A broken behavior",
  );
  fireEvent.keyDown(pill, { key: "Escape" });
  expect(screen.queryByRole("tooltip")).toBeNull();
  fireEvent.click(area);
  expect(onOpen).not.toHaveBeenCalled();
});

test("widens the time column for a date, the same for every row", () => {
  const list = () => document.querySelector<HTMLElement>(".ticket-rows")!;
  const view = renderList([ticket({ updated_at: new Date().toISOString() })]);
  expect(list().style.getPropertyValue("--time-chars")).toBe("3");
  view.unmount();

  const old = new Date(2001, 10, 25, 12).toISOString();
  renderList([ticket({ updated_at: old })]);
  const date = new Date(old).toLocaleDateString(undefined, {
    month: "short",
    day: "numeric",
    year: "numeric",
  });
  expect(list().style.getPropertyValue("--time-chars")).toBe(
    String(date.length),
  );
});

test("moving selection with ArrowDown and ArrowUp in a 50-row list redraws only the changed rows, and pointer entry redraws none", () => {
  const fifty = Array.from({ length: 50 }, (_, index) =>
    ticket({
      id: String(index + 1),
      reference: `T-KQ${index + 1}`,
      title: `Ticket ${index + 1}`,
    }),
  );
  const emptyProjects: Project[] = [];
  const emptyPlans: PlanChoice[] = [];
  const counter = createComponentDrawCounter();
  function SplitList() {
    const [selected, setSelected] = useState<string | null>("T-KQ1");
    return (
      <TestReads>
        <Profiler id="list" onRender={counter.onRender}>
          <TicketList
            tickets={fifty}
            selected={selected}
            onOpen={(reference) => setSelected(reference)}
            bulkSelection={[]}
            onToggle={vi.fn()}
            selectable={false}
            menu={{ projects: emptyProjects, plans: emptyPlans }}
            scope={{ ...scope }}
          />
        </Profiler>
      </TestReads>
    );
  }
  const { container } = render(<SplitList />);
  counter.attach(container);
  const firstRow = container.querySelector<HTMLButtonElement>(
    '[data-ticket-reference="T-KQ1"]',
  )!;
  firstRow.focus();
  rowDraws.length = 0;
  counter.reset();

  // Pointer entering and leaving rows draws nothing.
  for (const reference of ["T-KQ5", "T-KQ12", "T-KQ40"]) {
    const row = container
      .querySelector(`[data-ticket-reference="${reference}"]`)!
      .closest("li")!;
    fireEvent.pointerEnter(row);
    fireEvent.pointerLeave(row);
  }
  expect(rowDraws).toEqual([]);
  expect(counter.total()).toBe(0);

  // ArrowDown moves selection and focus from T-KQ1 to T-KQ2: only those two rows redraw.
  fireEvent.keyDown(firstRow, { key: "ArrowDown" });
  const secondRow = container.querySelector<HTMLButtonElement>(
    '[data-ticket-reference="T-KQ2"]',
  )!;
  expect(secondRow.getAttribute("aria-pressed")).toBe("true");
  expect(document.activeElement).toBe(secondRow);
  expect(new Set(rowDraws)).toEqual(new Set(["T-KQ1", "T-KQ2"]));
  expect(counter.total()).toBeGreaterThan(0);
  expect(counter.total()).toBeLessThanOrEqual(15_000);

  // ArrowUp returns to T-KQ1: again only T-KQ2 and T-KQ1 redraw.
  rowDraws.length = 0;
  counter.reset();
  fireEvent.keyDown(secondRow, { key: "ArrowUp" });
  expect(firstRow.getAttribute("aria-pressed")).toBe("true");
  expect(document.activeElement).toBe(firstRow);
  expect(new Set(rowDraws)).toEqual(new Set(["T-KQ1", "T-KQ2"]));
  expect(counter.total()).toBeGreaterThan(0);
  expect(counter.total()).toBeLessThanOrEqual(15_000);
});

test("a type change updates only the affected row", () => {
  const original = [
    ticket({ id: "1", reference: "T-KQ1", title: "First" }),
    ticket({ id: "2", reference: "T-KQ2", title: "Second" }),
    ticket({ id: "3", reference: "T-KQ3", title: "Third" }),
  ];
  const changed = {
    ...original[1]!,
    ticket_type: { id: "bug", name: "Bug", color: "red", icon: "bug" } as const,
  };
  const menu = { projects: [], plans: [] };
  const onOpen = vi.fn();
  const onToggle = vi.fn();
  const view = (tickets: Ticket[]) => (
    <TestReads>
      <TicketList
        tickets={tickets}
        selected={null}
        onOpen={onOpen}
        bulkSelection={[]}
        onToggle={onToggle}
        selectable={false}
        menu={menu}
        scope={scope}
      />
    </TestReads>
  );
  const { rerender } = render(view(original));
  rowDraws.length = 0;
  rerender(view([original[0]!, changed, original[2]!]));
  expect(screen.getByRole("button", { name: /Second.*Bug/ })).toBeTruthy();
  expect(new Set(rowDraws)).toEqual(new Set(["T-KQ2"]));
});

test("the type grouping shows whole-result counts, retains row statuses, and starts a ticket in its group", () => {
  const bug = { id: "bug", name: "Bug", color: "red", icon: "Bug" } as const;
  const onAdd = vi.fn();
  renderList(
    [ticket({ ticket_type: bug, status: "In review" }), inStatus(2, "Todo")],
    {
      typeGrouping: {
        counts: [
          { ticket_type: bug, count: 63 },
          { ticket_type: null, count: 1 },
        ],
        onAdd,
      },
    },
  );
  expect(
    screen
      .getAllByRole("heading", { level: 2 })
      .map((item) => item.textContent),
  ).toEqual(["Bug", "No type"]);
  expect(screen.getByText("63")).toBeTruthy();
  expect(screen.getByRole("img", { name: "In review" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Add Bug ticket" }));
  expect(onAdd).toHaveBeenCalledWith("bug", expect.any(HTMLButtonElement));
});
