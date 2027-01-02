// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { act, type ReactNode } from "react";
import { afterEach, expect, test, vi } from "vitest";
import type { LatestUpdate } from "@/lib/api/progress";
import type { Ticket } from "@/lib/api/client";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { InboxTriageCard } from "./InboxTriageCard";
import {
  InboxTriageContext,
  type TriageSelection,
} from "./inbox-triage-context";
import { TicketNavigation } from "./navigation";
import { AgentContext } from "./ticket-agent-context";
import type { Entry } from "./inboxModel";
import { InboxAttentionContext, type Attention } from "./use-inbox-attention";
import { onTicketUpdate } from "./activity-composer-request";
import { ariaKeyShortcuts } from "@/lib/shortcuts";
import type { StatusLine } from "@/components/ui/use-status-line";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
const opener = vi.hoisted(() => ({
  openUrl: vi.fn(async () => {}),
  revealItemInDir: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => bridge);
vi.mock("@tauri-apps/plugin-opener", () => opener);
window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

const ticket = (trashed: boolean, overrides: Partial<Ticket> = {}): Ticket => ({
  id: "1",
  reference: "T-KQ1",
  title: "Protocol",
  status: "Todo",
  trashed,
  body: "",
  project_id: null,
  plan_id: null,
  availability: null,
  tags: [],
  parent: null,
  children: [],
  prerequisites: [],
  ...overrides,
});

const entry = (over: Partial<Entry>): Entry => ({
  id: 1,
  reference: "T-KQ1",
  title: "Protocol",
  kind: "reminder",
  from_value: "",
  to_value: "2020-01-01T00:00:00Z",
  timestamp: new Date().toISOString(),
  read: false,
  editing_agent: null,
  ...over,
});

function attentionFor(selected: Entry, record: Ticket): Attention {
  return {
    entries: [selected],
    waitingChats: [],
    chats: [],
    needsCount: 0,
    loading: false,
    error: null,
    statuses: new Map([[record.reference, record.status]]),
    reminders: new Map(),
    latestStatusChanges: new Map([[record.reference, selected]]),
    reviewEntryIds: new Map([[record.reference, selected.id]]),
    reviewHistoryNumbers: new Map(
      record.status_history_number === undefined
        ? []
        : [[record.reference, record.status_history_number]],
    ),
    reload: vi.fn(),
  };
}

function card(
  selected: Entry,
  record: Ticket,
  update: LatestUpdate | null = null,
  show: StatusLine["show"] = () => {},
  attention = attentionFor(selected, record),
): ReactNode {
  const selection: TriageSelection = { kind: "entry", entry: selected };
  return (
    <TestReads primed={{ ticket: record }}>
      <AgentContext
        value={{
          reference: record.reference,
          openedWithCard: false,
          ready: true,
          state: null,
          reportUnknownAnswer: () => {},
          update,
        }}
      >
        <InboxTriageContext
          value={{
            selection,
            line: { show, dismiss: () => {} },
            chatId: null,
            position: null,
            setPosition: () => {},
            adjacent: () => {},
            registerWalk: () => {},
            choose: () => {},
          }}
        >
          <InboxAttentionContext value={attention}>
            <InboxTriageCard />
          </InboxAttentionContext>
        </InboxTriageContext>
      </AgentContext>
    </TestReads>
  );
}

afterEach(() => {
  cleanup();
  bridge.invoke.mockReset();
  opener.openUrl.mockReset();
});

test("a due reminder on a Ticket in Trash can be cleared, but not replied to", async () => {
  bridge.invoke.mockImplementation(async (command: string) =>
    command === "reminder" ? "2020-01-01T00:00:00Z" : undefined,
  );
  render(card(entry({}), ticket(true)));
  const clear = await screen.findByRole("button", { name: /Clear reminder/ });
  expect(
    clear.closest('[data-slot="card-footer"]')?.getAttribute("data-size"),
  ).toBe("wide");
  expect((clear as HTMLButtonElement).disabled).toBe(false);
  expect(
    (screen.getByRole("button", { name: /Snooze/ }) as HTMLButtonElement)
      .disabled,
  ).toBe(false);
  expect(
    (screen.getByRole("button", { name: /Reply/ }) as HTMLButtonElement)
      .disabled,
  ).toBe(true);
  // The copy names what is blocked; Clear and Snooze still work.
  expect(
    screen.getByText("Restore the Ticket to reply or change it."),
  ).toBeTruthy();
  fireEvent.click(clear);
  await vi.waitFor(() =>
    expect(bridge.invoke).toHaveBeenCalledWith(
      "set_reminder",
      expect.objectContaining({ reference: "T-KQ1", dueAt: null }),
    ),
  );
});

test("the triage card reads an Activity's Markdown brief as plain text", async () => {
  render(
    card(
      entry({
        kind: "activity",
        to_value: "Needs review of the **conflict** section.",
        editing_agent: "claude-code",
      }),
      ticket(false),
    ),
  );
  expect(
    await screen.findByText("Needs review of the conflict section."),
  ).toBeTruthy();
});

test("an In review triage card uses Quiet Footer Flow with Mark read leading, Remind/Reply/Move to Done trailing, evidence links, and shortcuts", async () => {
  const reviewTicket = ticket(false, {
    status: "In review",
    status_history_number: 42,
  });
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "list_evidence")
      return [
        {
          id: "ev-3",
          kind: "verification",
          name: "Lint",
          value: "Clean",
          created_at: "2026-12-01T10:10:00Z",
          updated_at: "2026-12-01T10:10:00Z",
          editing_agent: "claude-code",
        },
        {
          id: "ev-2",
          kind: "verification",
          name: "Vitest",
          value: "42 passed",
          created_at: "2026-12-01T10:05:00Z",
          updated_at: "2026-12-01T10:05:00Z",
          editing_agent: "claude-code",
        },
        {
          id: "ev-1",
          kind: "pull_request",
          name: "Restore ownership checks on workflow updates",
          value: "https://github.com/acme/repo/pull/42",
          created_at: "2026-12-01T10:00:00Z",
          updated_at: "2026-12-01T10:00:00Z",
          editing_agent: "claude-code",
        },
      ];
    if (command === "classify_github_pull_request")
      return { repository: "acme/repo", number: 42 };
    if (command === "show_ticket") return reviewTicket;
    if (command === "send_back_destination") return "Fixing";
    if (command === "change_ticket") return { ...reviewTicket, status: "Done" };
    return undefined;
  });

  const replies: Array<string | undefined> = [];
  const offReply = onTicketUpdate("T-KQ1", (quote) => replies.push(quote));
  try {
    render(
      card(
        entry({
          kind: "status",
          from_value: "In progress",
          to_value: "In review",
          editing_agent: "claude-code",
        }),
        reviewTicket,
      ),
    );

    const region = screen.getByRole("region", { name: "Inbox triage" });
    const prButton = await within(region).findByRole("button", {
      name: "#42 · Restore ownership checks on workflow updates",
    });
    expect(prButton.textContent).toBe("#42");
    const proof = within(region).getByRole("group", {
      name: "Review evidence",
    });
    expect(proof.contains(prButton)).toBe(true);
    const verificationTrigger = within(proof).getByRole("group", {
      name: "2 verification records",
    });
    expect(within(verificationTrigger).getByText("2")).toBeTruthy();
    expect(verificationTrigger.tabIndex).toBe(0);
    fireEvent.keyDown(document.body, { key: "Tab" });
    verificationTrigger.focus();
    const verificationDetails = within(await screen.findByRole("tooltip"));
    expect(verificationDetails.getByText("Vitest: 42 passed")).toBeTruthy();
    expect(verificationDetails.getByText("Lint: Clean")).toBeTruthy();
    fireEvent.click(prButton);
    await vi.waitFor(() =>
      expect(opener.openUrl).toHaveBeenCalledWith(
        "https://github.com/acme/repo/pull/42",
      ),
    );

    // Leading utility (Mark read) comes before trailing actions (Remind, Reply, Move to Done),
    // and shortcut hints stay aria-hidden so button names stay clean.
    const markRead = within(region).getByRole("button", { name: "Mark read" });
    const remind = within(region).getByRole("button", { name: "Remind" });
    const reply = within(region).getByRole("button", { name: "Reply" });
    const sendBack = within(region).getByRole("button", {
      name: "Ask for a change",
    });
    const done = within(region).getByRole("button", { name: "Move to Done" });

    expect(markRead.getAttribute("aria-keyshortcuts")).toBe(
      ariaKeyShortcuts("inbox-read"),
    );
    expect(remind.getAttribute("aria-keyshortcuts")).toBe(
      ariaKeyShortcuts("inbox-remind"),
    );
    expect(reply.getAttribute("aria-keyshortcuts")).toBe(
      ariaKeyShortcuts("inbox-reply"),
    );
    expect(done.getAttribute("aria-keyshortcuts")).toBe(
      ariaKeyShortcuts("inbox-primary"),
    );

    const footer = region.querySelector('[data-slot="card-footer"]');
    expect(footer).not.toBeNull();
    expect(footer?.getAttribute("data-size")).toBe("wide");
    const footerButtons = within(footer as HTMLElement).getAllByRole("button");
    expect(footerButtons).toEqual([markRead, remind, reply, sendBack, done]);

    sendBack.focus();
    fireEvent.keyDown(sendBack, { key: "b" });
    const reason = within(region).getByRole("textbox", {
      name: "What needs to change?",
    });
    expect(document.activeElement).toBe(reason);
    expect(
      await within(region).findByText("Moves the ticket to Fixing"),
    ).toBeTruthy();
    expect(
      within(region).getByRole("button", { name: "Ask for a change · Fixing" }),
    ).toBeTruthy();
    fireEvent.change(reason, { target: { value: "Check the retry." } });
    fireEvent.keyDown(reason, { key: "Escape" });
    expect(document.activeElement).toBe(
      within(region).getByRole("button", { name: "Ask for a change" }),
    );
    expect(
      bridge.invoke.mock.calls.some(([command]) => command === "send_back"),
    ).toBe(false);

    // Existing keyboard shortcuts (R, H, Mod+Enter, E) continue to work.
    fireEvent.keyDown(document.body, { key: "r" });
    expect(replies).toHaveLength(1);

    fireEvent.keyDown(document.body, { key: "h" });
    expect(await screen.findByText("Snooze until")).toBeTruthy();
    fireEvent.keyDown(document.body, { key: "Escape" });

    fireEvent.keyDown(document.body, { key: "Enter", ctrlKey: true });
    await vi.waitFor(() =>
      expect(bridge.invoke).toHaveBeenCalledWith(
        "change_ticket",
        expect.objectContaining({
          reference: "T-KQ1",
          patch: {
            status: "Done",
            expected_status: "In review",
            expected_status_history_number: 42,
          },
        }),
      ),
    );

    await vi.waitFor(() =>
      expect(
        within(region).getByRole("button", { name: "Mark read" }),
      ).toHaveProperty("disabled", false),
    );
    fireEvent.keyDown(document.body, { key: "e" });
    await vi.waitFor(() =>
      expect(bridge.invoke).toHaveBeenCalledWith(
        "set_inbox_read",
        expect.objectContaining({ ids: [1], read: true }),
      ),
    );
  } finally {
    offReply();
  }
});

test("an earlier Inbox review keeps its own event and cannot act on the next review", async () => {
  const first = entry({
    id: 1,
    kind: "status",
    from_value: "In progress",
    to_value: "In review",
    timestamp: "2026-12-01T10:00:00Z",
    editing_agent: "codex",
  });
  const second = {
    ...first,
    id: 2,
    timestamp: "2026-12-01T11:00:00Z",
    editing_agent: "claude-code",
  };
  const currentTicket = ticket(false, {
    status: "In review",
    status_history_number: 42,
  });
  const secondReport: LatestUpdate = {
    activity_id: "update-2",
    brief: { text: "Report for the second review", truncated: false },
    reported_at: "2026-12-01T10:59:00Z",
    updated_at: "2026-12-01T10:59:00Z",
    editing_agent: "claude-code",
    supporting_document_id: null,
  };
  const attention = {
    ...attentionFor(second, currentTicket),
    entries: [second, first],
  };
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "latest_review_report") return secondReport;
    if (command === "show_ticket") return currentTicket;
    return null;
  });
  const view = render(
    card(first, currentTicket, secondReport, undefined, attention),
  );
  expect(await screen.findByText("In review")).toBeTruthy();
  expect(screen.queryByText("Report for the second review")).toBeNull();
  expect(screen.queryByRole("button", { name: "Ask for a change" })).toBeNull();
  fireEvent.keyDown(document.body, { key: "b" });
  fireEvent.keyDown(document.body, { key: "Enter", ctrlKey: true });
  expect(
    screen.queryByRole("textbox", { name: "What needs to change?" }),
  ).toBeNull();
  expect(screen.getByRole("button", { name: "Move to Done" })).toHaveProperty(
    "disabled",
    true,
  );
  expect(
    bridge.invoke.mock.calls.some(([command]) => command === "change_ticket"),
  ).toBe(false);

  // The Ticket may refresh before Inbox does. The older Inbox projection
  // cannot authorize a write against the newer Ticket's number.
  const staleAttention = attentionFor(first, {
    ...currentTicket,
    status_history_number: 41,
  });
  view.rerender(
    card(first, currentTicket, secondReport, undefined, staleAttention),
  );
  expect(screen.getByRole("button", { name: "Move to Done" })).toHaveProperty(
    "disabled",
    true,
  );
  fireEvent.keyDown(document.body, { key: "b" });
  expect(
    screen.queryByRole("textbox", { name: "What needs to change?" }),
  ).toBeNull();

  view.rerender(card(second, currentTicket, null, undefined, attention));
  expect(await screen.findByText("Report for the second review")).toBeTruthy();
  fireEvent.keyDown(document.body, { key: "b" });
  expect(
    await screen.findByRole("textbox", { name: "What needs to change?" }),
  ).toBeTruthy();
});

test("an unbound Inbox entry cannot use the current status history guard", async () => {
  const selection = entry({
    kind: "status",
    from_value: "In progress",
    to_value: "In review",
  });
  const current = ticket(false, {
    status: "In review",
    status_history_number: 42,
  });
  const ambiguous = {
    ...attentionFor(selection, current),
    reviewEntryIds: new Map(),
  };
  bridge.invoke.mockResolvedValue(null);
  render(card(selection, current, null, undefined, ambiguous));
  const done = await screen.findByRole("button", { name: "Move to Done" });
  expect(done).toHaveProperty("disabled", true);
  expect(screen.queryByRole("button", { name: "Ask for a change" })).toBeNull();
  fireEvent.keyDown(document.body, { key: "b" });
  fireEvent.keyDown(document.body, { key: "Enter", ctrlKey: true });
  expect(
    screen.queryByRole("textbox", { name: "What needs to change?" }),
  ).toBeNull();
  expect(
    bridge.invoke.mock.calls.some(([command]) => command === "change_ticket"),
  ).toBe(false);
});

test("a current status-only review keeps decisions without borrowing an earlier note", async () => {
  const selection = entry({
    kind: "status",
    from_value: "In progress",
    to_value: "In review",
    editing_agent: "codex",
    timestamp: "2026-12-01T12:00:00Z",
  });
  const current = ticket(false, {
    status: "In review",
    status_history_number: 42,
  });
  const earlier: LatestUpdate = {
    activity_id: "earlier-cycle",
    brief: { text: "Report from the earlier review", truncated: false },
    reported_at: "2026-12-01T10:00:00Z",
    updated_at: "2026-12-01T10:00:00Z",
    editing_agent: "claude-code",
    supporting_document_id: null,
  };
  bridge.invoke.mockImplementation(
    async (
      command: string,
      input?: { expectedStatusHistoryNumber?: number },
    ) => {
      if (command === "latest_review_report")
        return input?.expectedStatusHistoryNumber === 42 ? null : earlier;
      if (command === "show_ticket") return current;
      if (command === "list_evidence") return [];
      return null;
    },
  );

  render(card(selection, current, earlier));
  await waitFor(() =>
    expect(bridge.invoke).toHaveBeenCalledWith("latest_review_report", {
      reference: current.reference,
      expectedStatusHistoryNumber: 42,
    }),
  );
  expect(screen.queryByText("Report from the earlier review")).toBeNull();
  const region = screen.getByRole("region", { name: "Inbox triage" });
  expect(region.querySelector("time")?.dateTime).toBe(selection.timestamp);
  expect(
    within(region).getByRole("button", { name: "Move to Done" }),
  ).toHaveProperty("disabled", false);
});

test("an already-resolved review disables Move to Done while keeping Reply and Mark read available", async () => {
  bridge.invoke.mockResolvedValue([]);
  render(
    card(
      entry({
        kind: "status",
        from_value: "In progress",
        to_value: "In review",
      }),
      ticket(false, { status: "Done" }),
    ),
  );
  const done = await screen.findByRole("button", { name: "Move to Done" });
  expect((done as HTMLButtonElement).disabled).toBe(true);
  expect(
    (screen.getByRole("button", { name: "Reply" }) as HTMLButtonElement)
      .disabled,
  ).toBe(false);
  expect(
    (screen.getByRole("button", { name: "Mark read" }) as HTMLButtonElement)
      .disabled,
  ).toBe(false);
});

test("Undo of Inbox completion is guarded by the returned completion revision", async () => {
  const review = ticket(false, {
    status: "In review",
    status_history_number: 42,
  });
  const done = { ...review, status: "Done", status_history_number: 50 };
  const show = vi.fn<StatusLine["show"]>();
  bridge.invoke.mockImplementation(
    async (command: string, input?: { patch?: { status: string } }) => {
      if (command === "show_ticket") return done;
      if (command === "change_ticket") {
        return input?.patch?.status === "Done" ? done : review;
      }
      return [];
    },
  );
  render(
    card(entry({ kind: "status", to_value: "In review" }), review, null, show),
  );

  fireEvent.click(screen.getByRole("button", { name: "Move to Done" }));
  await vi.waitFor(() => expect(show).toHaveBeenCalled());
  const undo = show.mock.lastCall?.[0].undo;
  expect(undo).toBeTypeOf("function");
  await act(async () => undo?.());
  expect(bridge.invoke).toHaveBeenCalledWith(
    "change_ticket",
    expect.objectContaining({
      reference: "T-KQ1",
      patch: {
        status: "In review",
        expected_status: "Done",
        expected_status_history_number: 50,
      },
    }),
  );
});

test("T-UB731: In review entry keeps Move to Done as the main button while blockers remain", async () => {
  const signal = fakeChangeSignal();
  const openTicket = vi.fn();
  const blockedTicket = ticket(false, {
    status: "In review",
    status_history_number: 42,
    prerequisites: [
      {
        reference: "T-KQ2",
        title: "Fix blocker first",
        status: "Todo",
        trashed: false,
        unresolved: true,
      },
      {
        reference: "T-KQ3",
        title: "Already merged",
        status: "Done",
        trashed: false,
        unresolved: false,
      },
    ],
  });
  let currentTicket: Ticket = blockedTicket;
  bridge.invoke.mockImplementation(async (command: string) =>
    command === "show_ticket" ? currentTicket : [],
  );
  const reviewEntry = entry({
    kind: "status",
    from_value: "In progress",
    to_value: "In review",
  });

  render(
    <TestReads primed={{ ticket: blockedTicket }} signal={signal}>
      <TicketNavigation value={openTicket}>
        <AgentContext
          value={{
            reference: blockedTicket.reference,
            openedWithCard: false,
            ready: true,
            state: null,
            reportUnknownAnswer: () => {},
            update: null,
          }}
        >
          <InboxTriageContext
            value={{
              selection: { kind: "entry", entry: reviewEntry },
              line: { show: () => {}, dismiss: () => {} },
              chatId: null,
              position: null,
              setPosition: () => {},
              adjacent: () => {},
              registerWalk: () => {},
              choose: () => {},
            }}
          >
            <InboxAttentionContext
              value={attentionFor(reviewEntry, blockedTicket)}
            >
              <InboxTriageCard />
            </InboxAttentionContext>
          </InboxTriageContext>
        </AgentContext>
      </TicketNavigation>
    </TestReads>,
  );

  const done = await screen.findByRole("button", { name: "Move to Done" });
  expect(done.getAttribute("data-variant")).toBe("default");
  expect((done as HTMLButtonElement).disabled).toBe(false);

  const blockerBtn = screen.getByRole("button", {
    name: "1 blocker still open",
  });
  expect(blockerBtn.getAttribute("data-variant")).toBe("attention");
  fireEvent.click(blockerBtn);

  const blockersDialog = within(
    await screen.findByRole("dialog", { name: "Blockers" }),
  );
  expect(blockersDialog.getByText("1 of 2 still open")).toBeTruthy();
  fireEvent.click(
    blockersDialog.getByRole("button", { name: /Fix blocker first/ }),
  );
  expect(openTicket).toHaveBeenCalledWith("T-KQ2");

  // Resolving all prerequisites live-promotes Move to Done to primary ink and removes the warning trigger.
  currentTicket = {
    ...blockedTicket,
    prerequisites: blockedTicket.prerequisites.map((blocker) => ({
      ...blocker,
      status: "Done",
      unresolved: false,
    })),
  };
  await act(async () => {
    signal.change();
  });

  await waitFor(() =>
    expect(
      screen
        .getByRole("button", { name: "Move to Done" })
        .getAttribute("data-variant"),
    ).toBe("default"),
  );
  expect(
    screen.queryByRole("button", { name: "1 blocker still open" }),
  ).toBeNull();
});

test("the review preview lists open checks separately from the summary", async () => {
  const report: LatestUpdate = {
    activity_id: "upd-open-checks",
    brief: {
      text: [
        "Implemented the tray framing and focus ring.",
        "",
        "## Open checks",
        "",
        "- [ ] Verify macOS build",
      ].join("\n"),
      truncated: false,
    },
    reported_at: "2026-11-28T03:00:00Z",
    updated_at: "2026-11-28T03:00:00Z",
    editing_agent: "codex",
    supporting_document_id: null,
  };
  bridge.invoke.mockImplementation(async (command: string) =>
    command === "latest_review_report" ? report : [],
  );
  render(
    card(
      entry({
        kind: "status",
        from_value: "In progress",
        to_value: "In review",
      }),
      ticket(false, { status: "In review", status_history_number: 42 }),
    ),
  );

  expect(
    await screen.findByText(/Implemented the tray framing and focus ring\./),
  ).toBeTruthy();
  expect(
    within(screen.getByRole("list", { name: "Open checks" })).getByText(
      "Verify macOS build",
    ),
  ).toBeTruthy();
  expect(screen.getAllByText("Verify macOS build")).toHaveLength(1);
});

test("a report that could not load says why and is announced", async () => {
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "latest_review_report")
      throw { code: "failed", message: "the disk is full" };
    return [];
  });
  render(
    card(
      entry({
        kind: "status",
        from_value: "In progress",
        to_value: "In review",
      }),
      ticket(false, { status: "In review", status_history_number: 42 }),
    ),
  );

  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("Couldn't");
  expect(within(alert).getByRole("button", { name: "Details" })).toBeTruthy();
});

const reviewOf = (place: Partial<NonNullable<Ticket["place"]>>) =>
  ticket(false, {
    status: "In review",
    status_history_number: 42,
    place: {
      workflow: { id: "flow", name: "Bug Fixing" },
      step: {
        id: "yours",
        name: "Your review",
        kind: "In review",
        color: "purple",
        default: false,
        start: false,
      },
      ticket_type: null,
      visit: { id: "visit-2", since: "2027-01-02T00:00:00Z", came_with: null },
      ...place,
    },
  });

const pressPrimary = () =>
  fireEvent.keyDown(document.body, { key: "Enter", ctrlKey: true });

const writes = () =>
  bridge.invoke.mock.calls.filter(([command]) =>
    ["change_ticket", "decide_outcome"].includes(command as string),
  );

test("an outdated check offers Check again in place of the way on, also to the shortcut", async () => {
  const review = reviewOf({
    check: {
      step: "iris-check",
      outcome: "Passed",
      passed: true,
      agent: "Iris",
      revision: "a11ce00",
      outdated: true,
      newer_revision: "b21e6fa",
      newer_by: "Folio",
    },
  });
  bridge.invoke.mockImplementation(async (command: string) =>
    command === "check_again" ? { kind: "runs", run: "run-9" } : [],
  );
  render(card(entry({ kind: "status", to_value: "In review" }), review));

  expect(await screen.findByText("Changed after this check")).toBeTruthy();
  expect(
    screen.getByText("Folio changed the fix after this check: b21e6fa"),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: /Move to Done/ })).toBeNull();
  pressPrimary();
  expect(writes()).toEqual([]);

  fireEvent.click(screen.getByRole("button", { name: "Check again" }));
  await vi.waitFor(() =>
    expect(bridge.invoke).toHaveBeenCalledWith("check_again", {
      requestId: expect.any(String),
      start: { reference: "T-KQ1", visit: "visit-2" },
    }),
  );
});

test("a review with no way on offers no move", async () => {
  const review = reviewOf({
    step: {
      id: "yours",
      name: "Your review",
      kind: "In review",
      color: "purple",
      default: false,
      start: false,
      outcomes: [
        {
          id: "back",
          name: "Ask for a change",
          to: { kind: "needs_info" as const },
        },
      ],
    },
    ways: [],
  });
  bridge.invoke.mockImplementation(async () => []);
  render(card(entry({ kind: "status", to_value: "In review" }), review));

  expect(
    await screen.findByRole("button", { name: /Ask for a change/ }),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: /Open review/ })).toBeNull();
  expect(screen.queryByRole("button", { name: /Move to Done/ })).toBeNull();
  pressPrimary();
  expect(writes()).toEqual([]);
});
