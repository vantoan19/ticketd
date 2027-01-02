// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Ticket } from "@/lib/api/client";
import {
  bridgeDefault,
  unknownCommands,
  registeredFileAvailability,
} from "@/test/bridge-defaults";
import { TickingChanges } from "@/test/ticking-changes";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { deferred } from "@/lib/workspace-reads/test-support";
import { OpenTicket } from "./open-ticket";
import { TestOpenTicket } from "./open-ticket/testing";
import { TicketPage } from "./TicketPage";
import { ChatClientContext, type ChatSummary } from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { createMockChatClient } from "@/features/chats/mock-client";
import {
  ChatFeatureContext,
  NO_CHAT_OVERVIEW,
} from "@/features/chats/use-chats";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);
vi.mock("@uiw/react-codemirror", () => ({ default: () => null }));
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView = () => {};

const ticket: Ticket = {
  id: "1",
  reference: "T-KQ1",
  title: "Ship the rail",
  body: "A description to read.",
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

// What the CLI has recorded as evidence; it grows while the page is open.
let evidence: object[] = [];
beforeEach(() => {
  evidence = [];
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command === "show_ticket") return ticket;
    if (command === "is_following") return false;
    if (command === "reminder") return null;
    if (command === "ticket_evidence_page")
      return { items: evidence, total: evidence.length };
    return bridgeDefault(command, args as { reference?: string });
  });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  bridge.invoke.mockReset();
  expect(unknownCommands.splice(0)).toEqual([]);
});

test("a slow ticket opening shows one named wait, then immediately yields to the ticket", async () => {
  vi.useFakeTimers();
  const pending = deferred<Ticket>();
  bridge.invoke.mockReturnValueOnce(pending.promise);
  render(
    <TickingChanges>
      <OpenTicket reference="T-KQ1">
        <p>Ticket loaded</p>
      </OpenTicket>
    </TickingChanges>,
  );

  act(() => void vi.advanceTimersByTime(299));
  expect(screen.queryByRole("status")).toBeNull();

  act(() => void vi.advanceTimersByTime(1));
  const status = screen.getAllByRole("status", { name: "Loading ticket" });
  expect(status).toHaveLength(1);
  expect(within(status[0]!).getByText("Loading ticket…")).toBeTruthy();

  await act(async () => pending.resolve(ticket));
  expect(screen.getByText("Ticket loaded")).toBeTruthy();
  expect(screen.queryByRole("status")).toBeNull();
});

test("a change made by the CLI appears in a section of the open page", async () => {
  render(
    <TickingChanges>
      <OpenTicket reference="T-KQ1">
        <TicketPage
          active
          projects={[]}
          plans={[]}
          select={vi.fn()}
          noteTarget={null}
          mention={null}
          onMention={vi.fn()}
        />
      </OpenTicket>
    </TickingChanges>,
  );
  await screen.findByDisplayValue("Ship the rail");
  expect(screen.queryByText("Unit tests passed")).toBeNull();
  // The CLI records evidence; the page learns of it at the next change.
  evidence = [
    {
      id: "1",
      kind: "verification",
      name: "Tests",
      value: "Unit tests passed",
      created_at: "now",
      updated_at: "now",
      editing_agent: null,
    },
  ];
  expect(
    await screen.findByText("Unit tests passed", {}, { timeout: 5000 }),
  ).toBeTruthy();
});

test("leaving the Board peek layout keeps the current file preview open", async () => {
  const attachment = {
    id: "proof-file",
    display_name: "proof.log",
    original_filename: "proof.log",
    size_bytes: 16,
    kind: "local_snapshot",
    locator: "proof-file/bytes/proof.log",
  };
  const answer = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command === "ticket_attachments") return [attachment];
    if (command === "attachment_workspace_id") return "workspace-test";
    if (command === "attachment_availability")
      return registeredFileAvailability(args, [attachment.id]);
    if (command === "attachment_preview")
      return {
        attachment,
        status: "unsupported",
        media_type: null,
        message: null,
        can_open: true,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    return answer(command, args);
  });
  const view = (openFromPeek?: () => void) => (
    <TestOpenTicket ticket={ticket}>
      <TicketPage
        active
        openFromPeek={openFromPeek}
        projects={[]}
        plans={[]}
        select={vi.fn()}
        noteTarget={null}
        mention={null}
        onMention={vi.fn()}
      />
    </TestOpenTicket>
  );
  const { rerender } = render(view(vi.fn()));
  fireEvent.click(await screen.findByRole("button", { name: "proof.log" }));
  const preview = await screen.findByRole("dialog", { name: "proof.log" });

  rerender(view());

  expect(screen.getByRole("dialog", { name: "proof.log" })).toBe(preview);
});

test.each([true, false])(
  "TicketPage shows unified Chats in rail=%s only when linked entries exist and opens sub-agents directly",
  async (rail) => {
    const requestChat = vi.fn();
    let linkedChats: ChatSummary[] = [];
    const client = {
      ...createMockChatClient({}),
      linkedTo: async () => linkedChats,
    };
    bridge.invoke.mockImplementation(async (command: string, args?: object) => {
      if (command === "show_ticket") return ticket;
      if (command === "is_following") return false;
      if (command === "reminder") return null;
      return bridgeDefault(command, args as { reference?: string });
    });
    const renderPage = (revision: number) => (
      <ChatClientContext value={client}>
        <ChatFeatureContext
          value={{
            overview: NO_CHAT_OVERVIEW,
            revision,
            openRequest: null,
            chatRequest: null,
            requestChat,
          }}
        >
          <TickingChanges>
            <OpenTicket reference="T-KQ1">
              <TicketPage
                active
                rail={rail}
                projects={[]}
                plans={[]}
                select={vi.fn()}
                noteTarget={null}
                mention={null}
                onMention={vi.fn()}
              />
            </OpenTicket>
          </TickingChanges>
        </ChatFeatureContext>
      </ChatClientContext>
    );
    const { rerender } = render(renderPage(0));
    await screen.findByDisplayValue("Ship the rail");
    expect(screen.queryByRole("button", { name: /^Chats:/ })).toBeNull();

    linkedChats = [
      {
        id: "c-plan",
        title: "Auth plan Chat",
        harness_id: "claude-code",
        harness_name: "Claude Code",
        tickets: [],
        retention: "active",
        activity: "idle",
        needs_you: false,
        created_at: "2026-11-10T09:00:00Z",
        updated_at: "2026-11-10T09:10:00Z",
        status: {
          rank: "idle",
          unseen: false,
          word: "Completed",
          label: "Completed",
        },
        muted: false,
        sub_agent: {
          id: "sa-pkce",
          title: "Check PKCE callback",
          status: "completed",
        },
      },
    ];
    rerender(renderPage(1));
    const trigger = await screen.findByRole("button", { name: "Chats: 1" });
    fireEvent.keyDown(trigger, { key: "Enter" });
    const item = await screen.findByRole("menuitem", {
      name: "Check PKCE callback, Sub-agent in Auth plan Chat, Completed",
    });
    fireEvent.click(item);
    expect(requestChat).toHaveBeenCalledWith({
      kind: "open",
      chatId: "c-plan",
      retention: "active",
      from: "T-KQ1",
      subAgent: "sa-pkce",
    });
  },
);

test.each([true, false])(
  "TicketPage shows failed Chats read error and Retry in rail=%s even when hideEmpty is set",
  async (rail) => {
    let shouldFail = true;
    const baseClient = createMockChatClient({});
    const linkedTo = vi.fn(async () => {
      if (shouldFail) {
        throw new Error("Chats lookup unavailable");
      }
      return [];
    });
    const client = {
      ...baseClient,
      linkedTo,
    };
    bridge.invoke.mockImplementation(async (command: string, args?: object) => {
      if (command === "show_ticket") return ticket;
      if (command === "is_following") return false;
      if (command === "reminder") return null;
      return bridgeDefault(command, args as { reference?: string });
    });
    render(
      <ChatClientContext value={client}>
        <ChatProvider>
          <TickingChanges>
            <OpenTicket reference="T-KQ1">
              <TicketPage
                active
                rail={rail}
                projects={[]}
                plans={[]}
                select={vi.fn()}
                noteTarget={null}
                mention={null}
                onMention={vi.fn()}
              />
            </OpenTicket>
          </TickingChanges>
        </ChatProvider>
      </ChatClientContext>,
    );

    expect(await screen.findByText("Couldn't load Chats")).toBeTruthy();
    expect(
      screen.queryByRole("button", { name: "Chat about this ticket" }),
    ).toBeNull();
    shouldFail = false;
    const callsBeforeRetry = linkedTo.mock.calls.length;
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() =>
      expect(screen.queryByText("Couldn't load Chats")).toBeNull(),
    );
    expect(linkedTo.mock.calls.length).toBeGreaterThan(callsBeforeRetry);
  },
);

test("a checklist in Trash shows its state without editing the ticket", async () => {
  render(
    <TestOpenTicket
      ticket={{ ...ticket, body: "- [ ] Confirm", trashed: true }}
    >
      <TicketPage
        active
        projects={[]}
        plans={[]}
        select={vi.fn()}
        noteTarget={null}
        mention={null}
        onMention={vi.fn()}
      />
    </TestOpenTicket>,
  );
  fireEvent.click(await screen.findByText("Confirm"));
  expect(screen.getByRole("img", { name: "Not done" })).toBeTruthy();
  expect(screen.queryByRole("checkbox")).toBeNull();
  expect(bridge.invoke).not.toHaveBeenCalledWith(
    "change_ticket",
    expect.anything(),
  );
});

test("Board Peek opens the linked subtickets from its context chip", async () => {
  const child = {
    reference: "T-KQ2",
    title: { text: "Finish the related work" },
    status: "Done" as const,
    trashed: false,
    unresolved: false,
  };
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    const fallback = bridgeDefault(command, args as { reference?: string });
    if (command !== "contextual_relationships") return fallback;
    return {
      relationships: {
        parent: null,
        children: { items: [child], next_offset: null },
        children_progress: { total: 1, done: 1 },
        prerequisites: { items: [], next_offset: null },
        blocking: { items: [], next_offset: null },
        related: { items: [], next_offset: null },
        discovered_while: { items: [], next_offset: null },
        discoveries: { items: [], next_offset: null },
        duplicate_of: null,
        duplicates: { items: [], next_offset: null },
      },
    };
  });
  render(
    <TestOpenTicket ticket={ticket}>
      <TicketPage
        active
        openFromPeek={vi.fn()}
        projects={[]}
        plans={[]}
        select={vi.fn()}
        noteTarget={null}
        mention={null}
        onMention={vi.fn()}
      />
    </TestOpenTicket>,
  );

  const linked = await screen.findByRole("region", { name: "Linked" });
  const subtickets = within(linked).getByRole("button", {
    name: /^Subtickets/,
    expanded: false,
  });
  fireEvent.click(screen.getByRole("button", { name: "1 of 1 subtickets" }));
  expect(subtickets.getAttribute("aria-expanded")).toBe("true");
});

test("shows the update in Activity when Inbox triage takes over the same ticket", async () => {
  const review = { ...ticket, status: "In review" };
  const activity = {
    id: "review-report",
    ticket_id: review.id,
    brief: "The rollout checks passed.",
    reported_at: "2026-11-25T10:00:00Z",
    updated_at: "2026-11-25T10:00:00Z",
    editing_agent: null,
  };
  const invoke = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation((command, args) => {
    if (command === "latest_review_report") {
      return {
        activity_id: activity.id,
        brief: { text: activity.brief, truncated: false },
        reported_at: activity.reported_at,
        updated_at: activity.updated_at,
        editing_agent: null,
        supporting_document_id: null,
      };
    }
    if (command === "activity_feed") return [{ type: "authored", activity }];
    return invoke(command, args);
  });
  const page = (triaging: boolean) => (
    <TestOpenTicket ticket={review}>
      <TicketPage
        active
        suppressDecisionCard={triaging}
        projects={[]}
        plans={[]}
        select={vi.fn()}
        noteTarget={null}
        mention={null}
        onMention={vi.fn()}
      />
    </TestOpenTicket>
  );
  const { rerender } = render(page(false));
  await screen.findByRole("button", { name: /Latest update.*shown above/ });

  rerender(page(true));
  const timeline = within(screen.getByRole("region", { name: "Activity" }));
  expect(timeline.getByText(activity.brief)).toBeTruthy();
  expect(timeline.queryByRole("button", { name: /shown above/ })).toBeNull();
});

test("Evidence previews the newest records inside the proof tray and expands behind the fold", async () => {
  const items = [
    "Deploy check",
    "Main build",
    "Unit tests",
    "Smoke run",
    "First check",
  ].map((name, index) => ({
    id: String(index),
    name,
    kind: "verification",
    value: `Outcome ${index}`,
    editing_agent: null,
    created_at: `2026-11-2${5 - index}T15:00:00Z`,
    updated_at: `2026-11-2${5 - index}T15:00:00Z`,
  }));
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command === "ticket_evidence_page") return { items, total: 5 };
    return bridgeDefault(command, args as { reference?: string });
  });
  render(
    <TestOpenTicket ticket={ticket}>
      <TicketPage
        active
        projects={[]}
        plans={[]}
        select={vi.fn()}
        noteTarget={null}
        mention={null}
        onMention={vi.fn()}
      />
    </TestOpenTicket>,
  );
  const section = within(
    await screen.findByRole("region", { name: "Evidence" }),
  );
  const fold = await section.findByRole("button", {
    name: "Show 1 more artifact",
  });
  const rows = () =>
    section
      .getAllByRole("listitem")
      .map((row) => within(row).getByText(/Outcome \d/).textContent);
  expect(rows()).toEqual(["Outcome 0", "Outcome 1", "Outcome 2", "Outcome 3"]);
  expect(fold.getAttribute("aria-expanded")).toBe("false");
  expect(section.getAllByRole("button", { name: "Add evidence" })).toHaveLength(
    1,
  );
  fireEvent.click(fold);
  expect(fold.getAttribute("aria-expanded")).toBe("true");
  expect(fold.textContent).toContain("Show fewer artifacts");
  expect(rows()).toEqual([
    "Outcome 0",
    "Outcome 1",
    "Outcome 2",
    "Outcome 3",
    "Outcome 4",
  ]);
});

test("saving a property reports the write once", async () => {
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command === "show_ticket" || command === "change_ticket")
      return { ...ticket, project_id: "p" };
    if (command === "is_following") return false;
    if (command === "reminder") return null;
    return bridgeDefault(command, args as { reference?: string });
  });
  const signal = fakeChangeSignal();
  render(
    <TestOpenTicket ticket={ticket} signal={signal}>
      <TicketPage
        active
        projects={[{ id: "p", name: "Project", path: "/p", paths: [] }]}
        plans={[]}
        select={vi.fn()}
        noteTarget={null}
        mention={null}
        onMention={vi.fn()}
      />
    </TestOpenTicket>,
  );
  await screen.findByDisplayValue("Ship the rail");
  for (let turn = 0; turn < 4; turn += 1) await act(async () => {});
  fireEvent.keyDown(
    screen.getByRole("button", { name: "Add ticket property" }),
    { key: "Enter" },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Project" }));
  fireEvent.click(await screen.findByRole("option", { name: "Project" }));
  await waitFor(() =>
    expect(bridge.invoke).toHaveBeenCalledWith(
      "change_ticket",
      expect.anything(),
    ),
  );
  for (let turn = 0; turn < 6; turn += 1) await act(async () => {});
  expect(signal.catchUps).toBe(1);
});

test("T-UB727: cached background TicketPage does not leak FloatingEditBar onto an active read-only ticket", async () => {
  const localTicket: Ticket = {
    ...ticket,
    id: "local-1",
    reference: "T-KQ1",
    title: "Local editable",
    body: "Draft body",
    source: null,
  };
  const externalTicket: Ticket = {
    ...ticket,
    id: "ext-2",
    reference: "T-EXT2",
    title: "GitHub RO ticket",
    body: "Owned by GitHub",
    source: {
      provider: "github",
      provider_name: "GitHub",
      place: "acme/api",
      number: "#418",
      status_choices: ["Todo", "In progress"],
      id: "418",
      locator: "acme/api#418",
      display: "acme/api#418",
      url: "https://github.com/acme/api/issues/418",
      origin: "imported",
      ownership: "external",
      state: { category: "open", name: "Open" },
      closure_unrecognized: false,
      last_refreshed_at: "2026-02-01T00:00:00Z",
      last_attempt_at: "2026-02-01T00:00:00Z",
      last_error: null,
      content_locked: true,
      status_locked: false,
      duplicate_target: null,
    },
  };
  bridge.invoke.mockImplementation(
    async (command: string, args?: { reference?: string }) => {
      if (command === "show_ticket")
        return args?.reference === "T-EXT2" ? externalTicket : localTicket;
      if (command === "is_following") return false;
      if (command === "reminder") return null;
      return bridgeDefault(command, args);
    },
  );

  const renderCached = (activeRef: "T-KQ1" | "T-EXT2") => (
    <section className="ticket-detail">
      <div className="detail-scroll">
        <TestOpenTicket ticket={localTicket}>
          <TicketPage
            active={activeRef === "T-KQ1"}
            projects={[]}
            plans={[]}
            select={vi.fn()}
            noteTarget={null}
            mention={null}
            onMention={vi.fn()}
          />
        </TestOpenTicket>
        <TestOpenTicket ticket={externalTicket}>
          <TicketPage
            active={activeRef === "T-EXT2"}
            projects={[]}
            plans={[]}
            select={vi.fn()}
            noteTarget={null}
            mention={null}
            onMention={vi.fn()}
          />
        </TestOpenTicket>
      </div>
    </section>
  );

  const { rerender } = render(renderCached("T-KQ1"));
  fireEvent.click(
    await screen.findByRole("group", { name: "Read description" }),
  );
  expect(
    await screen.findByRole("group", { name: "Edit controls" }),
  ).toBeTruthy();

  rerender(renderCached("T-EXT2"));
  await waitFor(() =>
    expect(screen.queryByRole("group", { name: "Edit controls" })).toBeNull(),
  );
  expect(screen.queryByRole("button", { name: "Done editing" })).toBeNull();

  rerender(renderCached("T-KQ1"));
  expect(
    await screen.findByRole("group", { name: "Edit controls" }),
  ).toBeTruthy();
});

test("6D notices fold behind one harmonized toggle when >= 2 notices exist and keep at most 1 primary button", async () => {
  const conflictTicket: Ticket = {
    ...ticket,
    id: "conflict-1",
    trashed: true,
    publication: {
      id: "pub-1",
      reference: "T-KQ1",
      provider: "github",
      destination: "acme/api",
      title: "Ship the rail",
      body: "A description to read.",
      state: "unresolved",
      started_at: "2026-02-01T00:00:00Z",
      updated_at: "2026-02-01T00:00:00Z",
      failure: { code: "unavailable", message: "timeout" },
      issue: null,
    },
    source: {
      provider: "github",
      provider_name: "GitHub",
      place: "acme/api",
      number: "#98",
      status_choices: ["Todo"],
      id: "98",
      locator: "acme/api#98",
      display: "acme/api#98",
      url: "https://github.com/acme/api/issues/98",
      origin: "imported",
      ownership: "external",
      state: { category: "open", name: "Open" },
      closure_unrecognized: false,
      last_refreshed_at: "2026-02-01T00:00:00Z",
      last_attempt_at: "2026-02-01T00:00:00Z",
      last_error: { code: "unavailable", message: "down" },
      unavailable: {
        code: "unavailable",
        message: "down",
        since: "2026-02-01T00:00:00Z",
      },
      content_locked: true,
      status_locked: false,
      duplicate_target: null,
    },
  };
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command === "show_ticket") return conflictTicket;
    if (command === "review_publication")
      return {
        attempt: conflictTicket.publication,
        provider_name: "GitHub",
        known: [],
        unknown: "whether GitHub created an issue.",
        note: "Publishing again is blocked.",
        actions: [],
        candidates: [],
        other_recent: [],
        search_ready_at: null,
        candidates_complete: true,
        lookup_failure: null,
      };
    if (command === "sync_conflicts")
      return [
        {
          kind: "ticket",
          id: "conflict-1",
          reference: "T-KQ1",
          title: "Ship the rail",
          fields: ["body"],
          detected_at: "2026-02-01T00:00:00Z",
          read: false,
        },
      ];
    if (command === "automation_run_list_for_ticket")
      return [
        {
          id: "run-1",
          automation_id: "auto-1",
          automation_name: "Nightly check",
          status: "needs_attention",
          reason: "Exited with code 1",
          needs_you: true,
          answer: null,
          automation_deleted: false,
          ticket: {
            id: "conflict-1",
            reference: "T-KQ1",
            title: "Ship the rail",
          },
          created_at: new Date().toISOString(),
        },
      ];
    return bridgeDefault(command, args as { reference?: string });
  });

  render(
    <TestOpenTicket ticket={conflictTicket}>
      <TicketPage
        active
        projects={[]}
        plans={[]}
        select={vi.fn()}
        noteTarget={null}
        mention={null}
        onMention={vi.fn()}
      />
    </TestOpenTicket>,
  );

  // Highest-priority notice (#1: Needs review) renders inline; remaining 4 fold behind toggle.
  expect(
    await screen.findByRole("region", { name: "Needs review" }),
  ).toBeTruthy();
  const stack = document.querySelector(".ticket-notices") as HTMLElement;
  expect(stack).toBeTruthy();
  expect(
    within(stack).queryByRole("region", { name: "Source unavailable" }),
  ).toBeNull();
  expect(
    within(stack).queryByText("In Trash. Relationships are kept."),
  ).toBeNull();

  const toggle = within(stack).getByRole("button", {
    name: /\+4 more notices.*5 total/i,
    expanded: false,
  });
  expect(
    stack.querySelectorAll('[data-slot="button"][data-variant="default"]')
      .length,
  ).toBeLessThanOrEqual(1);

  fireEvent.click(toggle);
  expect(toggle.getAttribute("aria-expanded")).toBe("true");
  expect(
    within(stack).getByRole("region", { name: "Publish outcome unknown" }),
  ).toBeTruthy();
  expect(
    within(stack).getByRole("region", { name: "Source unavailable" }),
  ).toBeTruthy();
  expect(
    within(stack).getByRole("region", {
      name: "Nightly check needs attention",
    }),
  ).toBeTruthy();
  expect(
    within(stack).getByText("In Trash. Relationships are kept."),
  ).toBeTruthy();

  // At most 1 primary button across the entire expanded notice stack.
  expect(
    stack.querySelectorAll('[data-slot="button"][data-variant="default"]')
      .length,
  ).toBeLessThanOrEqual(1);

  fireEvent.click(toggle);
  expect(toggle.getAttribute("aria-expanded")).toBe("false");
  expect(
    within(stack).queryByRole("region", { name: "Source unavailable" }),
  ).toBeNull();
});

test.each([
  ["it waits", { kind: "waits", reason: { kind: "you_start" } }],
  [
    "its run has no Chat yet",
    { kind: "working", since: "2027-01-02T00:00:00Z", driven: false },
  ],
])(
  "the step's card is on the page as soon as the ticket is: %s",
  async (_, standing) => {
    const held = {
      ...ticket,
      place: {
        workflow: { id: "bugs", name: "Bug Fixing" },
        step: {
          id: "fix",
          name: "Fixing",
          kind: "In progress",
          color: "neutral",
          default: false,
          start: false,
          who: { kind: "nobody" },
          outcomes: [],
        },
        ticket_type: null,
        visit: {
          id: "visit-1",
          since: "2027-01-02T00:00:00Z",
          came_with: null,
        },
        ways: [],
      },
      step_state: {
        reference: ticket.reference,
        visit: "visit-1",
        agent: null,
        run: null,
        chat_id: null,
        standing,
        check: false,
        own_work: [],
      },
    } as unknown as Ticket;
    const never = deferred<unknown>();
    bridge.invoke.mockImplementation(async (command: string, args?: object) => {
      if (command === "show_ticket") return held;
      // Its own read is slow: the card must not wait for it.
      if (command === "step_states") return never.promise;
      if (command === "is_following") return false;
      if (command === "reminder") return null;
      return bridgeDefault(command, args as { reference?: string });
    });
    render(
      <TickingChanges>
        <OpenTicket reference="T-KQ1">
          <TicketPage
            active
            projects={[]}
            plans={[]}
            select={vi.fn()}
            noteTarget={null}
            mention={null}
            onMention={vi.fn()}
          />
        </OpenTicket>
      </TickingChanges>,
    );
    await screen.findByDisplayValue("Ship the rail");
    expect(screen.getByRole("region", { name: "Step" })).toBeTruthy();
  },
);
