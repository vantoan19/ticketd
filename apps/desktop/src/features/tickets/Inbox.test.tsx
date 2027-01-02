import {
  ChatClientContext,
  chatSummarySchema,
  type TranscriptItem,
} from "@/features/chats/client";
import { inboxClient, type InboxAttention } from "@/lib/api/inbox";
import { client } from "@/lib/api/client";
import { browserClient } from "@/lib/api/browser";
import { BridgeFailure } from "@/lib/api/bridge-failure";
import { todayClient } from "@/lib/api/today";
import { TodayMenusContext } from "@/features/today/today-context";
import { writeReviewRestorations } from "./inbox-review-restoration";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import {
  ChatFeatureContext,
  NO_CHAT_OVERVIEW,
} from "@/features/chats/use-chats";
// @vitest-environment jsdom

import {
  act,
  cleanup,
  fireEvent,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { renderWithReads as render } from "@/test/render-with-reads";
import { afterEach, beforeEach, vi, test, expect } from "vitest";
import type { PlaceStore } from "@/app/navigation";
import { WorkspaceChangeProvider } from "@/lib/workspace-change";
import { Inbox } from "./Inbox";
import { InboxAttentionProvider } from "./inbox-attention";
import {
  InboxAttentionContext,
  useInboxAttention,
  type Attention,
} from "./use-inbox-attention";
import { InboxTriageContext, useInboxTriage } from "./inbox-triage-context";
import { InboxTriageProvider } from "./InboxTriageProvider";
import { InboxTriageCard } from "./InboxTriageCard";
import { ticketFor } from "./open-ticket/parts/ticket-fixture";
import { needsYou, type Entry } from "./inboxModel";
import type { Entry as HistoryEntry } from "@/lib/api/history";
import type { TicketStatus } from "@/lib/statuses";
import { RunNavigation } from "@/features/automations/navigation";
import {
  DocumentNavigation,
  PlanNavigation,
} from "@/features/documents/navigation";
import { TestReads } from "@/lib/workspace-reads/testing";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { setPreference } from "@/lib/preferences";
import {
  clearWorkspaceFailure,
  reportWorkspaceFailure,
} from "@/lib/workspace-state";
import userEvent from "@testing-library/user-event";

window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

const hours = (n: number) => new Date(Date.now() - n * 3600000).toISOString();

type ReviewStateFixture = {
  reference: string;
  status: TicketStatus;
  latest_status_change: HistoryEntry | null;
  status_history_number?: number;
  current_review_entry_id?: number;
  current_review_transition?: HistoryEntry;
};

type ReminderStateFixture = {
  reference: string;
  due_at: string;
};

let store: Entry[] = [];
let reviewStates: ReviewStateFixture[] = [];
let reminderStates: ReminderStateFixture[] | null = null;
let historyByRef: Record<string, HistoryEntry[]> = {};
let pendingTags: {
  record_kind: "document" | "attachment_tags";
  record_id: string;
  title: string;
}[] = [];
let attachmentTags: string[] = [];
let needsInfo: object[] = [];
const calls: { command: string; args: Record<string, unknown> }[] = [];

function defaultReminders(): ReminderStateFixture[] {
  const seen = new Set<string>();
  const reminders: ReminderStateFixture[] = [];
  for (const item of store) {
    if (item.kind !== "reminder" || seen.has(item.reference)) continue;
    seen.add(item.reference);
    reminders.push({ reference: item.reference, due_at: item.to_value });
  }
  return reminders;
}

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (command: string, args: Record<string, unknown> = {}) => {
    calls.push({ command, args });
    if (command === "sync_conflicts") return [];
    if (command === "sync_notices")
      return pendingTags.map((notice) => ({
        ...notice,
        id: `notice-${notice.record_id}`,
        kind: "tag_assignments_waiting",
        reference: null,
        candidates: ["started", "done"],
        read: false,
        timestamp: hours(0),
      }));
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "record_attachment_open") return hours(0);
    if (command === "attachment_availability")
      return (args.ids as string[]).includes("file-stable")
        ? [{ id: "file-stable", state: "downloaded", progress: null }]
        : [];
    if (command === "attachment_preview")
      return {
        attachment: {
          id: args.id,
          display_name: "Notes.txt",
          original_filename: "notes.txt",
          size_bytes: 1,
          kind: "local_snapshot",
          locator: "file/bytes/notes.txt",
        },
        status: "missing",
        media_type: null,
        can_open: false,
        message: null,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    if (command === "attachment_tags") return attachmentTags;
    if (command === "ticket_tag_vocabulary")
      return {
        groups: [{ id: "phase", name: "Phase", scope: ["files"] }],
        tags: [
          { id: "started", name: "started", group_id: "phase" },
          { id: "done", name: "done", group_id: "phase" },
        ],
        read_only: false,
      };
    if (command === "set_attachment_tag_group_value") {
      attachmentTags =
        typeof args.nextTagId === "string" ? [args.nextTagId] : [];
      return attachmentTags;
    }
    if (command === "set_inbox_read") {
      const ids = args.ids as number[];
      store = store.map((e) =>
        ids.includes(e.id) ? { ...e, read: args.read as boolean } : e,
      );
    }
    if (command === "ticket_history")
      return historyByRef[args.reference as string] ?? [];
    if (command === "reminder")
      return (
        store.find(
          (e) => e.reference === args.reference && e.kind === "reminder",
        )?.to_value ?? null
      );
    if (command === "latest_review_report") return null;
    if (command === "ticket_attachments") return [];
    if (command === "inbox_attention") {
      return {
        entries: store,
        reviews: reviewStates,
        reminders: reminderStates ?? defaultReminders(),
        needs_info: needsInfo,
      };
    }
    if (command === "inbox") {
      const offset = args.offset as number;
      const limit = args.limit as number;
      return store
        .filter((e) => !args.unreadOnly || !e.read)
        .slice(offset, offset + limit);
    }
  }),
}));

function entry(over: Partial<Entry> & Pick<Entry, "id">): Entry {
  return {
    reference: `T-KQ${over.id}`,
    title: `Ticket ${over.id}`,
    kind: "status",
    from_value: "Todo",
    to_value: "Done",
    timestamp: hours(0),
    read: false,
    editing_agent: null,
    ...over,
  };
}

beforeEach(() => {
  calls.length = 0;
  pendingTags = [];
  attachmentTags = [];
  needsInfo = [];
  reviewStates = [];
  reminderStates = null;
  historyByRef = {};
  localStorage.clear();
  store = [
    entry({ id: 1, reference: "T-KQ1", title: "First" }),
    entry({
      id: 2,
      reference: "T-KQ2",
      title: "Finding",
      kind: "activity",
      from_value: "note-id",
      to_value: "Original note",
      editing_agent: "agent",
    }),
  ];
});
afterEach(() => {
  cleanup();
  clearWorkspaceFailure();
  vi.useRealTimers();
  vi.restoreAllMocks();
  localStorage.clear();
});

test("opening an entry marks it read and shown entries can be marked together", async () => {
  const select = vi.fn();
  render(<Inbox revision={0} select={select} onBrowse={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: /T-KQ1.*First/ }));
  expect(select).toHaveBeenCalledWith("T-KQ1");
  await waitFor(() => expect(store[0]?.read).toBe(true));
  const unreadState = { selector: ".sr-only" };
  await waitFor(() =>
    expect(screen.getAllByText("Unread", unreadState)).toHaveLength(1),
  );
  fireEvent.click(screen.getByRole("button", { name: "Mark all read" }));
  await waitFor(() =>
    expect(screen.queryByText("Unread", unreadState)).toBeNull(),
  );
  expect(store.every((e) => e.read)).toBe(true);
});

test("opens pending tag assignments by saved identity and puts File Undo inside the preview", async () => {
  pendingTags = [
    { record_kind: "document", record_id: "doc-stable", title: "Guide" },
    {
      record_kind: "attachment_tags",
      record_id: "file-stable",
      title: "Notes.txt",
    },
  ];
  attachmentTags = ["started"];
  setPreference("attachmentDetails", false);
  const openDocument = vi.fn();
  const user = userEvent.setup();
  const select = vi.fn();
  render(
    <DocumentNavigation.Provider value={openDocument}>
      <Inbox revision={0} select={select} onBrowse={vi.fn()} />
    </DocumentNavigation.Provider>,
    { wrapper: TestReads },
  );

  await user.click(await screen.findByRole("button", { name: /^Guide/ }));
  expect(openDocument).toHaveBeenCalledWith("doc-stable", "Back to Inbox");
  await user.click(await screen.findByRole("button", { name: /^Notes.txt/ }));
  const preview = within(
    await screen.findByRole("dialog", { name: "Notes.txt" }),
  );
  expect(calls).toContainEqual({
    command: "attachment_preview",
    args: { workspace: "workspace", id: "file-stable" },
  });
  const details = preview.getByRole("complementary", { name: "Details" });
  await user.click(
    await within(details).findByRole("button", { name: "Edit tags" }),
  );
  await user.click(await screen.findByRole("option", { name: "done" }));
  await user.keyboard("{Escape}");
  await user.click(await preview.findByRole("button", { name: "Undo" }));
  expect(calls).toContainEqual({
    command: "set_attachment_tag_group_value",
    args: {
      id: "file-stable",
      groupId: "phase",
      expectedTagId: "done",
      nextTagId: "started",
    },
  });
  expect(select).not.toHaveBeenCalled();
});

test("opens the note identified by an inbox entry and shows its text", async () => {
  const select = vi.fn();
  render(<Inbox revision={0} select={select} onBrowse={vi.fn()} />);
  fireEvent.click(
    await screen.findByRole("button", { name: /T-KQ2.*Finding/ }),
  );
  expect(select).toHaveBeenCalledWith("T-KQ2", "note-id");
  expect(screen.getByText(/Original note/).textContent).toBe(
    "agent: Original note",
  );
});

test("groups entries by local day and never shows internal event keys", async () => {
  store = [
    entry({ id: 1, title: "Now", timestamp: hours(0) }),
    entry({
      id: 2,
      title: "Long ago",
      read: true,
      kind: "relationship:discovered-while",
      from_value: "",
      to_value: "T-KQ9",
      timestamp: hours(24 * 10),
    }),
  ];
  const view = render(
    <Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />,
  );
  await screen.findByText("Now");
  fireEvent.click(screen.getByRole("button", { name: "Show read entries" }));
  await screen.findByText("Long ago");
  expect(screen.getByRole("heading", { name: /^Updates/ })).toBeTruthy();
  expect(screen.getByRole("heading", { name: /^Earlier/ })).toBeTruthy();
  expect(screen.getByText("Discovered while working on T-KQ9")).toBeTruthy();
  expect(view.container.textContent).not.toMatch(/relationship:/);
});

test("an empty Needs you group stays caught up while updates remain", async () => {
  render(<Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />);
  await screen.findByText("First");
  expect(screen.getByText("You're all caught up")).toBeTruthy();
  expect(screen.queryByRole("radio", { name: "Unread" })).toBeNull();
  expect(screen.getByRole("heading", { name: /Updates/ })).toBeTruthy();
});

test("an empty Inbox offers a way back to All tickets", async () => {
  store = [];
  const browse = vi.fn();
  render(<Inbox revision={0} select={vi.fn()} onBrowse={browse} />);
  expect(await screen.findByText("You're all caught up")).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Show read entries" }),
  ).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Browse all tickets" }));
  expect(browse).toHaveBeenCalledOnce();
});

test("loads older entries on request", async () => {
  store = Array.from({ length: 70 }, (_, i) => entry({ id: 200 - i }));
  render(<Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />);
  await waitFor(() => expect(screen.getAllByRole("listitem")).toHaveLength(50));
  // The heading counts every update, not just the rows shown, and the pager
  // names how many the next page holds.
  expect(screen.getByRole("heading", { name: /^Updates\s*70$/ })).toBeTruthy();
  fireEvent.click(
    screen.getByRole("button", { name: "Show 20 more Inbox entries" }),
  );
  await waitFor(() => expect(screen.getAllByRole("listitem")).toHaveLength(70));
  expect(screen.getByRole("heading", { name: /^Updates\s*70$/ })).toBeTruthy();
  expect(screen.queryByRole("button", { name: /Show .* more/ })).toBeNull();
});

test("an Activity's Markdown brief reads as plain text in its row", async () => {
  store = [
    entry({
      id: 3,
      title: "Protocol",
      kind: "activity",
      from_value: "note-id",
      to_value: "Needs review of the **conflict** section.",
      editing_agent: "claude-code",
    }),
  ];
  render(<Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />);
  expect((await screen.findByText(/Needs review/)).textContent).toBe(
    "claude-code: Needs review of the conflict section.",
  );
});

test("row actions are real buttons reachable by keyboard focus and mark one entry", async () => {
  render(<Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />);
  const row = (await screen.findByText("First")).closest("li")!;
  const action = within(row).getByRole("button", {
    name: "Mark T-KQ1 change read",
  });
  action.focus();
  expect(document.activeElement).toBe(action);
  fireEvent.click(action);
  await waitFor(() =>
    expect(
      within(row).getByRole("button", { name: "Mark T-KQ1 change unread" }),
    ).toBeTruthy(),
  );
  expect(store.find((e) => e.id === 2)?.read).toBe(false);
});

test("snoozing a due reminder reschedules it without marking the entry read", async () => {
  store = [
    entry({
      id: 7,
      reference: "T-KQ7",
      title: "Remember",
      kind: "reminder",
      from_value: "",
      to_value: "2020-01-01T00:00:00Z",
    }),
  ];
  render(<Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />);
  expect(await screen.findByText("Your reminder is due")).toBeTruthy();
  const before = Date.now();
  // Snooze is a menu whose rows say when the reminder returns (list I-03).
  fireEvent.keyDown(
    screen.getByRole("button", { name: "Snooze reminder for T-KQ7" }),
    { key: "Enter" },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: /^In 1 hour/ }));
  await waitFor(() =>
    expect(calls.some((c) => c.command === "set_reminder")).toBe(true),
  );
  const call = calls.find((c) => c.command === "set_reminder")!;
  expect(call.args.reference).toBe("T-KQ7");
  const due = new Date(call.args.dueAt as string).getTime();
  expect(due).toBeGreaterThanOrEqual(before + 3600000 - 1000);
  expect(store[0]!.read).toBe(false);
});

test("only reminders offer Snooze", async () => {
  render(<Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />);
  await screen.findByText("First");
  expect(screen.queryByRole("button", { name: /Snooze/ })).toBeNull();
});

test("a deleted update reads as deleted and opens the ticket with its id", async () => {
  store = [
    entry({
      id: 9,
      title: "Gone",
      kind: "activity",
      from_value: "note-id",
      to_value: "Old",
      deleted: true,
    }),
  ];
  const select = vi.fn();
  render(<Inbox revision={0} select={select} onBrowse={vi.fn()} />);
  expect(await screen.findByText("Update deleted")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: /Gone/ }));
  expect(select).toHaveBeenCalledWith("T-KQ9", "note-id");
});

test("E marks the focused entry read without opening it", async () => {
  const select = vi.fn();
  render(<Inbox revision={0} select={select} onBrowse={vi.fn()} />);
  const row = await screen.findByRole("button", { name: /T-KQ1.*First/ });
  row.focus();
  fireEvent.keyDown(row, { key: "e" });
  await waitFor(() => expect(store[0]?.read).toBe(true));
  expect(select).not.toHaveBeenCalled();
});

test("entry shortcuts retain focus after opening and Snooze has a visible heading", async () => {
  store = [
    entry({ id: 7, kind: "reminder", to_value: "2020-01-01T00:00:00Z" }),
  ];
  render(<Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />);
  const row = await screen.findByRole("button", { name: /T-KQ7.*Ticket 7/ });
  fireEvent.click(row);
  expect(document.activeElement).toBe(row);
  fireEvent.keyDown(row, { key: "h" });
  expect(await screen.findByText("Snooze until")).toBeTruthy();
});

test("an old due reminder stays ahead of newer Updates beyond the first page", async () => {
  store = [
    ...Array.from({ length: 55 }, (_, i) => entry({ id: i + 1 })),
    entry({
      id: 99,
      kind: "reminder",
      title: "Old reminder",
      timestamp: hours(72),
      to_value: "2020-01-01T00:00:00Z",
      read: true,
    }),
  ];
  render(<Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />);
  expect(await screen.findByText("Old reminder")).toBeTruthy();
  expect(screen.getAllByRole("listitem")[0]?.textContent).toContain(
    "Old reminder",
  );
});

function approvalSummary() {
  const now = new Date().toISOString();
  return chatSummarySchema.parse({
    id: "chat-approval",
    title: "Run checks",
    harness_id: "codex",
    harness_name: "codex",
    tickets: [
      { reference: "T-KQ2", status: "Todo" },
      { reference: "T-KQ1", status: "Todo" },
    ],
    retention: "active",
    activity: "waiting",
    needs_you: true,
    created_at: now,
    updated_at: now,
    status: { rank: "approval", unseen: true, word: "Approval needed" },
    muted: false,
  });
}

/** Combined Inbox attention Chat read: active plus archived Approval/Question, and all archived. */
function attentionListing(...summaries: ReturnType<typeof approvalSummary>[]) {
  return async () => {
    const active = summaries.filter(
      (summary) => summary.retention === "active",
    );
    const archived = summaries.filter(
      (summary) => summary.retention === "archived",
    );
    return {
      active: [
        ...active,
        ...archived.filter(
          (summary) =>
            summary.status.rank === "approval" ||
            summary.status.rank === "question",
        ),
      ],
      archived,
    };
  };
}

test("a Chat entry reads like its Chats row and keeps Chat read and open actions", async () => {
  const client = createMockChatClient();
  vi.spyOn(client, "listAttentionChats").mockImplementation(
    attentionListing(approvalSummary()),
  );
  const markRead = vi.spyOn(client, "markRead").mockResolvedValue();
  const requestChat = vi.fn();
  const select = vi.fn();
  render(
    <ChatClientContext value={client}>
      <ChatFeatureContext
        value={{
          overview: NO_CHAT_OVERVIEW,
          revision: 0,
          openRequest: null,
          chatRequest: null,
          requestChat,
        }}
      >
        <Inbox revision={0} select={select} onBrowse={vi.fn()} />
      </ChatFeatureContext>
    </ChatClientContext>,
  );
  const row = await screen.findByRole("button", { name: /^Run checks/ });
  // The harness mark, the Chat's name, then its status word.
  expect(row.textContent).toMatch(/Run checks.*Approval needed/);
  expect(row.textContent).not.toContain("T-KQ");
  fireEvent.click(row);
  expect(requestChat).toHaveBeenCalledWith({
    kind: "open",
    chatId: "chat-approval",
    retention: "active",
  });
  expect(select).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Mark all read" }));
  await waitFor(() => expect(markRead).toHaveBeenCalledWith("chat-approval"));
  expect(
    calls
      .filter((call) => call.command === "set_inbox_read")
      .every((call) =>
        (call.args.ids as number[]).every((id) => typeof id === "number"),
      ),
  ).toBe(true);
  expect(screen.getByRole("heading", { name: /Needs you/ })).toBeTruthy();
});

function chatInbox(
  client: ReturnType<typeof createMockChatClient>,
  revision = 0,
  triage = false,
) {
  const inbox = <Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />;
  return (
    <ChatClientContext value={client}>
      <ChatFeatureContext
        value={{
          overview: NO_CHAT_OVERVIEW,
          revision,
          openRequest: null,
          chatRequest: null,
          requestChat: vi.fn(),
        }}
      >
        {triage ? (
          <InboxTriageContext
            value={{
              selection: null,
              line: { show: () => {}, dismiss: () => {} },
              chatId: null,
              position: null,
              setPosition: () => {},
              adjacent: () => {},
              registerWalk: () => {},
              choose: () => {},
            }}
          >
            {inbox}
          </InboxTriageContext>
        ) : (
          inbox
        )}
      </ChatFeatureContext>
    </ChatClientContext>
  );
}

test("an unread waiting Chat's mark button marks it read, not unread", async () => {
  store = [];
  const client = createMockChatClient();
  vi.spyOn(client, "listAttentionChats").mockImplementation(
    attentionListing(approvalSummary()),
  );
  const markRead = vi.spyOn(client, "markRead").mockResolvedValue();
  const markUnread = vi.spyOn(client, "markUnread").mockResolvedValue();
  render(chatInbox(client));
  fireEvent.click(
    await screen.findByRole("button", { name: "Mark Run checks read" }),
  );
  await waitFor(() => expect(markRead).toHaveBeenCalledWith("chat-approval"));
  expect(markUnread).not.toHaveBeenCalled();
});

test("read failures and standalone runs stay in Needs you, and Continue targets the interrupted turn", async () => {
  const openRun = vi.fn();
  store = [
    {
      id: 1,
      reference: "",
      title: "Nightly link check",
      kind: "automation_run",
      from_value: "run-1",
      to_value: "The shop didn’t answer.",
      timestamp: hours(3),
      read: true,
      editing_agent: "Nightly link check",
      run_needs_you: true,
    },
  ];
  const client = createMockChatClient();
  client.continueInterrupted = vi.fn().mockResolvedValue(undefined);
  const stopped = chatSummarySchema.parse({
    ...approvalSummary(),
    activity: "failed",
    status: {
      rank: "failed",
      unseen: false,
      word: "Stopped",
      attention_turn: "turn-7",
      can_continue: true,
    },
  });
  vi.spyOn(client, "listAttentionChats").mockImplementation(
    attentionListing(stopped),
  );
  render(
    <RunNavigation.Provider value={openRun}>
      {chatInbox(client)}
    </RunNavigation.Provider>,
  );
  const needs = await screen.findByRole("region", { name: /Needs you/ });
  await userEvent.click(
    within(needs).getByRole("button", { name: "Continue" }),
  );
  await waitFor(() =>
    expect(client.continueInterrupted).toHaveBeenCalledWith(
      stopped.id,
      "turn-7",
    ),
  );
  await userEvent.click(within(needs).getByRole("button", { name: "Fix" }));
  expect(openRun).toHaveBeenCalledWith("run-1");
});

test("a held approval shows the live read state and leaves after it is answered", async () => {
  store = [];
  const client = createMockChatClient();
  const listAttentionChats = vi
    .spyOn(client, "listAttentionChats")
    .mockImplementation(attentionListing(approvalSummary()));
  const { rerender } = render(chatInbox(client, 0, true));
  const row = await screen.findByRole("button", { name: /^Run checks/ });
  act(() => row.focus());
  expect(screen.getByRole("button", { name: "Mark all read" })).toBeTruthy();

  const waiting = approvalSummary();
  const seen = chatSummarySchema.parse({
    ...waiting,
    status: { ...waiting.status, unseen: false },
  });
  listAttentionChats.mockImplementation(attentionListing(seen));
  rerender(chatInbox(client, 1, true));
  await screen.findByRole("button", { name: "Mark Run checks unread" });
  expect(screen.queryByRole("button", { name: "Mark all read" })).toBeNull();

  const resumed = chatSummarySchema.parse({
    ...seen,
    activity: "working",
    needs_you: false,
    status: { rank: "working", unseen: false, word: "Working" },
  });
  listAttentionChats.mockImplementation(attentionListing(resumed));
  rerender(chatInbox(client, 2, true));
  await waitFor(() =>
    expect(screen.queryByRole("button", { name: /^Run checks/ })).toBeNull(),
  );
});

test("a failed Chat refresh keeps waiting Chats visible while new reminders arrive", async () => {
  const client = createMockChatClient();
  const listChats = vi.spyOn(client, "listChats");
  const listAttentionChats = vi
    .spyOn(client, "listAttentionChats")
    .mockImplementation(attentionListing(approvalSummary()));
  const view = (
    chatRevision: number,
    workspaceGeneration = 0,
    inboxRevision = 0,
  ) => (
    <ChatClientContext value={client}>
      <ChatFeatureContext
        value={{
          overview: NO_CHAT_OVERVIEW,
          revision: chatRevision,
          workspaceGeneration,
          openRequest: null,
          chatRequest: null,
          requestChat: vi.fn(),
        }}
      >
        <Inbox revision={inboxRevision} select={vi.fn()} onBrowse={vi.fn()} />
      </ChatFeatureContext>
    </ChatClientContext>
  );
  const { rerender } = render(view(0));
  await screen.findByRole("button", { name: /^Run checks/ });

  listAttentionChats.mockRejectedValue(new Error("Chat read failed"));
  store.push(
    entry({
      id: 3,
      title: "New reminder",
      kind: "reminder",
      to_value: hours(1),
    }),
  );
  rerender(view(0, 0, 1));
  expect(await screen.findByText("New reminder")).toBeTruthy();
  expect(screen.getByRole("button", { name: /^Run checks/ })).toBeTruthy();
  expect(await screen.findByText("Couldn't load waiting Chats.")).toBeTruthy();
  expect(listChats).not.toHaveBeenCalled();

  listAttentionChats.mockImplementation(attentionListing());
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await waitFor(() =>
    expect(screen.queryByRole("button", { name: /^Run checks/ })).toBeNull(),
  );
  expect(screen.queryByText("Couldn't load waiting Chats.")).toBeNull();

  listAttentionChats.mockImplementation(attentionListing(approvalSummary()));
  rerender(view(1, 0, 1));
  await screen.findByRole("button", { name: /^Run checks/ });
  vi.spyOn(inboxClient, "attention").mockRejectedValue(
    new Error("Inbox read failed"),
  );
  listAttentionChats.mockRejectedValueOnce(new Error("Chat read failed"));
  rerender(view(2, 1, 1));
  expect(screen.queryByRole("button", { name: /^Run checks/ })).toBeNull();
  expect(await screen.findByText("Couldn’t load the Inbox")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /^Run checks/ })).toBeNull();
  expect(listChats).not.toHaveBeenCalled();
});

test("a failing navigation refresh settles the Inbox while its first read is pending", async () => {
  let finishInitial!: (attention: InboxAttention) => void;
  const attentionRead = vi
    .spyOn(inboxClient, "attention")
    .mockReturnValueOnce(
      new Promise((resolve) => {
        finishInitial = resolve;
      }),
    )
    .mockRejectedValueOnce(new Error("Inbox read failed"));

  function LoadingState() {
    const attention = useInboxAttention();
    return (
      <output>{attention?.loading ? "Loading Inbox" : "Inbox settled"}</output>
    );
  }

  let navigate!: (direction: 1 | -1) => void;
  render(
    <InboxAttentionProvider>
      <LoadingState />
      <InboxTriageContext
        value={{
          selection: null,
          line: { show: () => {}, dismiss: () => {} },
          chatId: null,
          position: null,
          setPosition: () => {},
          adjacent: () => {},
          registerWalk: (callback) => {
            navigate = callback;
          },
          choose: () => {},
        }}
      >
        <Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />
      </InboxTriageContext>
    </InboxAttentionProvider>,
  );
  expect(screen.getByText("Loading Inbox")).toBeTruthy();
  await act(async () => navigate(1));
  const title = "Couldn't load the next Inbox entry.";
  expect(await screen.findByText(title)).toBeTruthy();
  expect(screen.getByText("Inbox settled")).toBeTruthy();

  await act(async () =>
    finishInitial({ entries: [], reviews: [], reminders: [] }),
  );
  expect(screen.getByText(title)).toBeTruthy();
  attentionRead.mockRestore();
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  expect(
    await screen.findByRole("button", { name: /T-KQ1.*First/ }),
  ).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
});

test("the open entry's position counts every entry, not only the loaded rows", async () => {
  store = Array.from({ length: 60 }, (_, i) =>
    entry({ id: i + 1, timestamp: hours(i / 100) }),
  );
  const setPosition = vi.fn();
  const first = store[0]!;
  render(
    <InboxTriageContext
      value={{
        selection: { kind: "entry", entry: first },
        line: { show: () => {}, dismiss: () => {} },
        chatId: null,
        position: null,
        setPosition,
        adjacent: () => {},
        registerWalk: () => {},
        choose: () => {},
      }}
    >
      <Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />
    </InboxTriageContext>,
  );
  await waitFor(() =>
    expect(setPosition).toHaveBeenLastCalledWith({ index: 1, total: 60 }),
  );
  // The first page holds 50 rows, so 10 are still paged out of the list.
  expect(screen.getAllByRole("listitem")).toHaveLength(50);
});

test("Inbox lists exactly the Chats the Chat overview counts as needing you", async () => {
  const at = "2026-11-16T00:00:00Z";
  const options = [{ id: "ok", label: "Allow once" }];
  const approval: TranscriptItem = {
    kind: "request",
    id: "approval-request",
    at,
    request: "approval",
    title: "wants to run",
    command: "npm test",
    options,
    state: "pending",
    free_text: false,
  };
  const question: TranscriptItem = {
    kind: "request",
    id: "question-request",
    at,
    request: "question",
    title: "Codex is asking you",
    subject: "Fail open or closed?",
    options,
    state: "pending",
    free_text: false,
  };
  const client = createMockChatClient({
    chats: [
      { chat: chatState({ id: "a", title: "Approve it" }), items: [approval] },
      { chat: chatState({ id: "q", title: "Answer it" }), items: [question] },
      {
        chat: chatState({ id: "f", title: "Failed one", activity: "failed" }),
        items: [],
      },
      // Archived Chats count; Trash does not.
      {
        chat: chatState({
          id: "arch",
          title: "Archived approval",
          retention: "archived",
        }),
        items: [approval],
      },
      {
        chat: chatState({
          id: "bin",
          title: "Trashed approval",
          retention: "trashed",
        }),
        items: [approval],
      },
      {
        chat: chatState({
          id: "w",
          title: "Still working",
          activity: "working",
        }),
        items: [],
      },
      { chat: chatState({ id: "i", title: "Quiet one" }), items: [] },
    ],
  });
  const { needs_you } = await client.overview();
  expect(needs_you).toBe(4);
  render(
    <ChatClientContext value={client}>
      <Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />
    </ChatClientContext>,
  );
  await screen.findByRole("button", { name: /^Approve it/ });
  const shown = screen
    .getAllByRole("button", {
      name: /^(Approve it|Answer it|Failed one|Archived approval)/,
    })
    .map((row) => row.textContent);
  expect(shown).toHaveLength(needs_you);
  expect(
    screen.queryByRole("button", { name: /^Trashed approval/ }),
  ).toBeNull();
  expect(
    screen.queryByRole("button", { name: /^(Still working|Quiet one)/ }),
  ).toBeNull();
  expect(
    screen.getByRole("heading", { name: /Needs you/ }).textContent,
  ).toContain(String(needs_you));
});

test.each([
  { interaction: "dismisses the Chat", reject: false },
  { interaction: "selects a different entry", reject: true },
])(
  "an abandoned Inbox walk is silent when the person $interaction",
  async ({ reject }) => {
    const chat = approvalSummary();
    let finish!: (value: Attention) => void;
    let fail!: (reason: Error) => void;
    const readLatest = vi.fn(
      () =>
        new Promise<Attention>((resolve, reject) => {
          finish = resolve;
          fail = reject;
        }),
    );
    const attention: Attention = {
      entries: store,
      waitingChats: [chat],
      chats: [chat],
      needsCount: 1,
      loading: false,
      error: null,
      statuses: new Map(),
      reminders: new Map(),
      latestStatusChanges: new Map(),
      reload: vi.fn(),
      readLatest,
    };
    function Controls() {
      const triage = useInboxTriage();
      return (
        <>
          <output aria-label="Selected Inbox item">
            {triage?.selection?.kind === "chat"
              ? triage.selection.chat.id
              : (triage?.selection?.entry.reference ?? "none")}
          </output>
          <button type="button" onClick={() => triage?.adjacent(1)}>
            Next Inbox item
          </button>
          <button type="button" onClick={() => triage?.choose(null)}>
            Close Inbox Chat
          </button>
        </>
      );
    }
    render(
      <InboxAttentionContext value={attention}>
        <InboxTriageProvider active>
          <Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />
          <Controls />
        </InboxTriageProvider>
      </InboxAttentionContext>,
    );
    const selection = () =>
      screen.getByLabelText("Selected Inbox item").textContent;
    fireEvent.click(await screen.findByRole("button", { name: /^Run checks/ }));
    expect(selection()).toBe(chat.id);
    fireEvent.click(screen.getByRole("button", { name: "Next Inbox item" }));
    expect(readLatest).toHaveBeenCalledTimes(1);

    if (reject) {
      fireEvent.click(screen.getByRole("button", { name: /T-KQ2.*Finding/ }));
      await act(async () => fail(new Error("Abandoned read failed")));
      expect(selection()).toBe("T-KQ2");
    } else {
      fireEvent.click(screen.getByRole("button", { name: "Close Inbox Chat" }));
      await act(async () => finish(attention));
      expect(selection()).toBe("none");
    }
    expect(
      screen.queryByText("Couldn't load the next Inbox entry."),
    ).toBeNull();
  },
);

test("returning to the Inbox reselects an entry that sits beyond the first page", async () => {
  store = Array.from({ length: 60 }, (_, i) =>
    entry({ id: i + 1, timestamp: hours(i / 100) }),
  );
  const select = vi.fn();
  const places: PlaceStore = {
    recall: (() => ({ selected: "entry:60" })) as PlaceStore["recall"],
    remember: vi.fn(),
    forget: vi.fn(),
  };
  render(
    <Inbox revision={0} select={select} onBrowse={vi.fn()} places={places} />,
  );
  await waitFor(() => expect(select).toHaveBeenCalledWith("T-KQ60"));
  // Its page is revealed so the row it selects is on screen.
  expect(screen.getAllByRole("listitem")).toHaveLength(60);
});

test("updates on one ticket share a row that opens and marks them all", async () => {
  store[1] = { ...store[1]!, reference: "T-KQ1" };
  render(
    <InboxTriageProvider active>
      <Inbox
        revision={0}
        select={vi.fn()}
        selected="T-KQ1"
        onBrowse={vi.fn()}
      />
    </InboxTriageProvider>,
  );
  const row = await screen.findByRole("button", { name: /T-KQ1.*1 more/ });
  expect(screen.getAllByRole("button", { name: /T-KQ1.*Unread/ })).toHaveLength(
    1,
  );
  fireEvent.click(row);
  expect(row.closest(".inbox-entry")?.getAttribute("aria-current")).toBe(
    "true",
  );
  await waitFor(() => expect(store.every((item) => item.read)).toBe(true));
});

test("returning after a removed event selects and focuses its next surviving neighbor", async () => {
  // An hour apart: entries made in the same millisecond have no fixed order.
  store[1] = { ...store[1]!, timestamp: hours(1) };
  store.push(entry({ id: 3, title: "Neighbor", timestamp: hours(2) }));
  const select = vi.fn();
  let saved: unknown;
  const places: PlaceStore = {
    recall: (() => saved) as PlaceStore["recall"],
    remember: (_destination, _key, value) => {
      saved = value;
    },
    forget: vi.fn(),
  };
  const view = () => (
    <InboxTriageProvider active>
      <Inbox revision={0} select={select} onBrowse={vi.fn()} places={places} />
    </InboxTriageProvider>
  );
  const { unmount } = render(view());
  fireEvent.click(
    await screen.findByRole("button", { name: /T-KQ2.*Finding/ }),
  );
  unmount();
  store = store.filter((item) => item.id !== 2);
  select.mockClear();
  render(view());
  const neighbor = await screen.findByRole("button", {
    name: /T-KQ3.*Neighbor/,
  });
  await waitFor(() => expect(select).toHaveBeenCalledWith("T-KQ3"));
  expect(document.activeElement).toBe(neighbor);
});

test("right-clicking an update opens the ticket, read and copy actions in order", async () => {
  const select = vi.fn();
  const writeText = vi.fn(async () => {});
  Object.defineProperty(navigator, "clipboard", {
    value: { writeText },
    configurable: true,
  });
  vi.spyOn(todayClient, "list").mockResolvedValue({
    day: "2020-01-01",
    next_read_ms: 1000,
    rows: [],
  });
  render(
    <TodayMenusContext.Provider value>
      <Inbox revision={0} select={select} onBrowse={vi.fn()} />
    </TodayMenusContext.Provider>,
    { wrapper: TestReads },
  );
  const row = await screen.findByRole("button", { name: /T-KQ1.*First/ });
  fireEvent.contextMenu(row);
  const menu = await screen.findByRole("menu", { name: "T-KQ1 actions" });
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual([
    "Open ticket↵",
    "Add to TodayD",
    "Mark as readE",
    "Copy reference",
    "Copy Markdown link",
  ]);
  fireEvent.click(
    within(menu).getByRole("menuitem", { name: "Copy Markdown link" }),
  );
  await waitFor(() =>
    expect(writeText).toHaveBeenCalledWith("[T-KQ1](ticketd://ticket/T-KQ1)"),
  );
  fireEvent.contextMenu(row);
  fireEvent.click(
    await screen.findByRole("menuitem", { name: /^Copy reference/ }),
  );
  await waitFor(() => expect(writeText).toHaveBeenCalledWith("T-KQ1"));
  fireEvent.contextMenu(row);
  fireEvent.click(
    await screen.findByRole("menuitem", { name: /^Mark as read/ }),
  );
  await waitFor(() => expect(store[0]?.read).toBe(true));
  fireEvent.contextMenu(row);
  expect(
    await screen.findByRole("menuitem", { name: /^Mark as unread/ }),
  ).toBeTruthy();
});

test("a read-only workspace disables Add to Today in an update menu", async () => {
  reportWorkspaceFailure("workspace_read_only", "");
  vi.spyOn(todayClient, "list").mockResolvedValue({
    day: "2020-01-01",
    next_read_ms: 1000,
    rows: [],
  });
  render(
    <TodayMenusContext.Provider value>
      <Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />
    </TodayMenusContext.Provider>,
    { wrapper: TestReads },
  );
  fireEvent.contextMenu(
    await screen.findByRole("button", { name: /T-KQ1.*First/ }),
  );
  const add = await screen.findByRole("menuitem", { name: /^Add to Today/ });
  expect(add.getAttribute("aria-disabled")).toBe("true");
  expect(add.textContent).toContain("This workspace is read-only.");
});

test("a reminder's menu snoozes with times shown as values", async () => {
  store = [
    entry({
      id: 7,
      reference: "T-KQ7",
      title: "Remember",
      kind: "reminder",
      from_value: "",
      to_value: "2020-01-01T00:00:00Z",
    }),
  ];
  render(<Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />);
  fireEvent.contextMenu(
    await screen.findByRole("button", { name: /T-KQ7.*Remember/ }),
  );
  const trigger = await screen.findByRole("menuitem", { name: /^Snooze/ });
  expect(
    screen.getByRole("menuitem", { name: "Dismiss reminder" }),
  ).toBeTruthy();
  fireEvent.keyDown(trigger, { key: "ArrowRight" });
  fireEvent.click(await screen.findByRole("menuitem", { name: /^In 1 hour/ }));
  await waitFor(() =>
    expect(calls.some((c) => c.command === "set_reminder")).toBe(true),
  );
  expect(store[0]!.read).toBe(false);
});

test("dismissing a linked reminder ticks Today and Undo restores both in one write", async () => {
  const reference = "T-KQ7";
  const day = "2020-01-01";
  const due = `${day}T00:00:00Z`;
  store = [entry({ id: 7, reference, kind: "reminder", to_value: due })];
  const list = vi.spyOn(todayClient, "list").mockResolvedValue({
    day,
    next_read_ms: 1000,
    rows: [
      {
        todo: {
          id: "linked-todo",
          target: { type: "record", kind: "ticket", id: reference },
          bucket: { date: day },
          rank: 0,
          origin: {
            id: "origin",
            created_at: due,
            actor: null,
            device_label: null,
            checkout_label: null,
            channel: "desktop",
            source_label: null,
          },
          note: null,
          delegation: null,
          updated_at: due,
          revision: "1",
          deleted_at: null,
        },
        source: {
          reference,
          title: "Remember",
          trashed: false,
          missing: false,
          status: "Todo",
        },
        tick: null,
        reminder: { due_at: due, standalone: false, due: true },
      },
    ],
  });
  const [linked] = (await list.getMockImplementation()!()).rows;
  const change = vi
    .spyOn(todayClient, "changeReminder")
    .mockResolvedValueOnce({
      ...linked!,
      tick: {
        todo_id: linked!.todo.id,
        day,
        done: true,
        updated_at: due,
        revision: "tick",
        snapshot: linked!.todo,
      },
      previous_todo: linked!.todo,
      previous_tick: null,
    })
    .mockResolvedValue(null);
  render(<Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />);
  fireEvent.contextMenu(
    await screen.findByRole("button", { name: /T-KQ7.*Ticket 7/ }),
  );
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Dismiss reminder" }),
  );
  const undo = await screen.findByRole("button", { name: "Undo" });
  expect(list).not.toHaveBeenCalled();
  expect(change).toHaveBeenCalledWith(
    { reference, expected: due, due_at: null, tick_joined: true },
    null,
    expect.any(String),
  );
  const request = change.mock.calls[0]![2];
  fireEvent.click(undo);
  await waitFor(() =>
    expect(change).toHaveBeenLastCalledWith(
      { reference, expected: null, due_at: due },
      { operation: "undo", request_id: request },
      expect.any(String),
    ),
  );
});

test("the current review's context menu opens the reason composer for that review", async () => {
  const review = entry({
    id: 42,
    title: "Review the proof",
    to_value: "In review",
    review_cycle: {
      id: "proof-review",
      plan_id: null,
      plan_name: null,
      started_at: null,
      deferred_until: null,
    },
  });
  store = [review];
  reviewStates = [
    {
      reference: review.reference,
      status: "In review",
      latest_status_change: null,
      status_history_number: 2,
      current_review_entry_id: review.id,
    },
  ];
  render(
    <TestReads
      primed={{
        ticket: ticketFor(review.reference, {
          title: review.title,
          status: "In review",
          status_history_number: 2,
        }),
      }}
    >
      <InboxAttentionProvider revision={0}>
        <InboxTriageProvider active>
          <Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />
          <InboxTriageCard />
        </InboxTriageProvider>
      </InboxAttentionProvider>
    </TestReads>,
  );
  fireEvent.contextMenu(
    await screen.findByRole("button", { name: /T-KQ42.*Review the proof/ }),
  );
  const menu = await screen.findByRole("menu", { name: "T-KQ42 actions" });
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual([
    "Open ticket↵",
    "Move to Done",
    "Ask for a change",
    "Mark as readE",
    "Copy reference",
    "Copy Markdown link",
    "Dismiss",
  ]);
  fireEvent.click(
    within(menu).getByRole("menuitem", { name: "Ask for a change" }),
  );
  expect(
    await screen.findByRole("textbox", { name: "What needs to change?" }),
  ).toBeTruthy();
  expect(calls.some(({ command }) => command === "send_back")).toBe(false);
});

test("the row menu offers no move for a review with an outdated check", async () => {
  const review = entry({
    id: 42,
    to_value: "In review",
    review_cycle: {
      id: "proof-review",
      plan_id: null,
      plan_name: null,
      started_at: null,
      deferred_until: null,
    },
  });
  store = [review];
  reviewStates = [
    {
      reference: review.reference,
      status: "In review",
      latest_status_change: null,
      status_history_number: 2,
      current_review_entry_id: review.id,
    },
  ];
  vi.spyOn(client, "showTicket").mockResolvedValue(
    ticketFor(review.reference, {
      status: "In review",
      status_history_number: 2,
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
        check: {
          step: "iris-check",
          outcome: "Passed",
          passed: true,
          agent: "Iris",
          outdated: true,
        },
      },
    }),
  );
  render(
    <TestReads>
      <Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />
    </TestReads>,
  );
  fireEvent.contextMenu(
    await screen.findByRole("button", { name: /T-KQ42.*Ticket 42/ }),
  );
  const menu = within(
    await screen.findByRole("menu", { name: "T-KQ42 actions" }),
  );
  await waitFor(() =>
    expect(menu.queryByRole("menuitem", { name: "Move to Done" })).toBeNull(),
  );
  expect(menu.getByRole("menuitem", { name: "Ask for a change" })).toBeTruthy();
});

test("a failed review ticket read disables the menu decisions and offers retry", async () => {
  const review = entry({
    id: 42,
    to_value: "In review",
    review_cycle: {
      id: "proof-review",
      plan_id: null,
      plan_name: null,
      started_at: null,
      deferred_until: null,
    },
  });
  store = [review];
  reviewStates = [
    {
      reference: review.reference,
      status: "In review",
      latest_status_change: null,
      status_history_number: 2,
      current_review_entry_id: review.id,
    },
  ];
  const offline = new BridgeFailure(
    "offline",
    "Request could not reach the service",
  );
  const read = vi
    .spyOn(client, "showTicket")
    .mockRejectedValueOnce(offline)
    .mockResolvedValueOnce(
      ticketFor(review.reference, {
        status: "In review",
        status_history_number: 2,
      }),
    )
    .mockRejectedValue(offline);
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />
    </TestReads>,
  );
  fireEvent.contextMenu(
    await screen.findByRole("button", { name: /T-KQ42.*Ticket 42/ }),
  );
  const menu = within(
    await screen.findByRole("menu", { name: "T-KQ42 actions" }),
  );
  const move = menu.getByRole("menuitem", { name: "Move to Done" });
  const ask = menu.getByRole("menuitem", { name: "Ask for a change" });
  async function expectFailure() {
    await waitFor(() => {
      for (const item of [move, ask]) {
        expect(item.getAttribute("aria-disabled")).toBe("true");
        expect(item.textContent).toContain(
          "ticketd can't reach the service. Check the connection.",
        );
      }
    });
  }
  await expectFailure();
  fireEvent.click(menu.getByRole("menuitem", { name: "Retry loading ticket" }));
  await waitFor(() => {
    expect(move.getAttribute("aria-disabled")).toBeNull();
    expect(ask.getAttribute("aria-disabled")).toBeNull();
  });
  act(() => signal.change());
  await waitFor(() => expect(read).toHaveBeenCalledTimes(3));
  await expectFailure();
});

test("a source-owned review's menu opens the source for completion", async () => {
  const review = entry({
    id: 42,
    to_value: "In review",
    review_cycle: {
      id: "source-review",
      plan_id: null,
      plan_name: null,
      started_at: null,
      deferred_until: null,
    },
  });
  store = [review];
  reviewStates = [
    {
      reference: review.reference,
      status: "In review",
      latest_status_change: null,
      status_history_number: 2,
      current_review_entry_id: review.id,
    },
  ];
  const url = "https://github.com/acme/api/issues/98";
  const openSource = vi
    .spyOn(browserClient, "openExternalUrl")
    .mockResolvedValue(undefined);
  render(
    <TestReads
      primed={{
        ticket: ticketFor(review.reference, {
          status: "In review",
          status_history_number: 2,
          source: {
            provider: "github",
            provider_name: "GitHub",
            place: "acme/api",
            number: "#98",
            status_choices: ["Todo", "In progress", "In review"],
            id: "98",
            locator: "acme/api#98",
            display: "acme/api#98",
            url,
            origin: "imported",
            ownership: "external",
            state: { category: "open", name: "Open" },
            closure_unrecognized: false,
            last_refreshed_at: null,
            last_attempt_at: null,
            last_error: null,
            content_locked: true,
            status_locked: false,
            duplicate_target: null,
          },
        }),
      }}
    >
      <Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />
    </TestReads>,
  );
  fireEvent.contextMenu(
    await screen.findByRole("button", { name: /T-KQ42.*Ticket 42/ }),
  );
  const link = await screen.findByRole("menuitem", { name: "Open on GitHub" });
  expect(screen.queryByRole("menuitem", { name: "Move to Done" })).toBeNull();
  fireEvent.click(link);
  await waitFor(() => expect(openSource).toHaveBeenCalledWith(url));
});

function renderAttentionHarness(
  client = createMockChatClient(),
  initial = {
    workspaceChange: 0,
    inboxRevision: 0,
    chatRevision: 0,
    workspaceGeneration: 0,
  },
) {
  let latest: Attention | null = null;
  function Sink() {
    latest = useInboxAttention();
    return null;
  }
  const tree = (props: typeof initial) => (
    <ChatClientContext value={client}>
      <ChatFeatureContext
        value={{
          overview: NO_CHAT_OVERVIEW,
          revision: props.chatRevision,
          workspaceGeneration: props.workspaceGeneration,
          openRequest: null,
          chatRequest: null,
          requestChat: vi.fn(),
        }}
      >
        <WorkspaceChangeProvider value={props.workspaceChange}>
          <InboxAttentionProvider revision={props.inboxRevision}>
            <Sink />
          </InboxAttentionProvider>
        </WorkspaceChangeProvider>
      </ChatFeatureContext>
    </ChatClientContext>
  );
  const view = render(tree(initial));
  return {
    read: () => latest,
    rerender: (next: typeof initial) => view.rerender(tree(next)),
  };
}

test("issues one inbox_attention read with zero per-entry Ticket, history, or reminder fetches", async () => {
  const reviewTimestamp = "2026-12-01T09:00:00Z";
  const due = "2020-01-01T00:00:00Z";
  store = [
    entry({
      id: 11,
      reference: "T-KQ1",
      title: "Agent review",
      kind: "status",
      from_value: "In progress",
      to_value: "In review",
      timestamp: reviewTimestamp,
      editing_agent: "codex",
    }),
    entry({
      id: 12,
      reference: "T-KQ2",
      title: "Due reminder",
      kind: "reminder",
      from_value: "",
      to_value: due,
      timestamp: due,
    }),
    entry({
      id: 13,
      reference: "T-KQ3",
      title: "Missing reminder",
      kind: "reminder",
      from_value: "",
      to_value: due,
      timestamp: due,
    }),
    entry({
      id: 14,
      reference: "T-KQ4",
      title: "Update note",
      kind: "activity",
      from_value: "act-1",
      to_value: "Progress update",
      editing_agent: "codex",
    }),
  ];
  reviewStates = [
    {
      reference: "T-KQ1",
      status: "In review",
      latest_status_change: {
        kind: "status",
        from_value: "In progress",
        to_value: "In review",
        timestamp: reviewTimestamp,
        editing_agent: "codex",
      },
    },
  ];
  reminderStates = [{ reference: "T-KQ2", due_at: due }];

  const harness = renderAttentionHarness();
  await waitFor(() => expect(harness.read()?.loading).toBe(false));

  const attention = harness.read()!;
  expect(attention.needsCount).toBe(2);
  expect(
    attention.entries
      .filter((item) => needsYou(item, attention, new Date()))
      .map((item) => item.id),
  ).toEqual([11, 12]);
  expect(
    calls.filter((call) => call.command === "inbox_attention"),
  ).toHaveLength(1);
  expect(calls.some((call) => call.command === "inbox")).toBe(false);
  expect(calls.some((call) => call.command === "show_ticket")).toBe(false);
  expect(calls.some((call) => call.command === "ticket_history")).toBe(false);
  expect(calls.some((call) => call.command === "reminder")).toBe(false);
  expect(calls.some((call) => call.command === "attachment_workspace_id")).toBe(
    false,
  );
});

test("decouples Chat-only refreshes from Ticket reads without double-firing Chats on mount or scope change", async () => {
  const client = createMockChatClient();
  const listChats = vi.spyOn(client, "listChats");
  const listAttentionChats = vi
    .spyOn(client, "listAttentionChats")
    .mockImplementation(attentionListing(approvalSummary()));
  const props = {
    workspaceChange: 0,
    inboxRevision: 0,
    chatRevision: 0,
    workspaceGeneration: 0,
  };

  const harness = renderAttentionHarness(client, props);
  await waitFor(() => expect(harness.read()?.loading).toBe(false));
  expect(
    calls.filter((call) => call.command === "inbox_attention"),
  ).toHaveLength(1);
  expect(listAttentionChats).toHaveBeenCalledTimes(1);
  expect(listChats).not.toHaveBeenCalled();

  calls.length = 0;
  listAttentionChats.mockClear();
  listAttentionChats.mockImplementation(attentionListing());
  harness.rerender({ ...props, chatRevision: 1 });
  await waitFor(() => expect(harness.read()?.waitingChats).toEqual([]));
  expect(
    calls.filter((call) => call.command === "inbox_attention"),
  ).toHaveLength(0);
  expect(listAttentionChats).toHaveBeenCalledTimes(1);

  calls.length = 0;
  listAttentionChats.mockClear();
  harness.rerender({ ...props, chatRevision: 1, workspaceChange: 1 });
  await waitFor(() =>
    expect(
      calls.filter((call) => call.command === "inbox_attention"),
    ).toHaveLength(1),
  );
  expect(listAttentionChats).toHaveBeenCalledTimes(1);

  calls.length = 0;
  listAttentionChats.mockClear();
  harness.rerender({
    ...props,
    chatRevision: 1,
    workspaceChange: 1,
    workspaceGeneration: 1,
  });
  await waitFor(() => expect(harness.read()?.loading).toBe(false));
  expect(
    calls.filter((call) => call.command === "inbox_attention"),
  ).toHaveLength(1);
  expect(listAttentionChats).toHaveBeenCalledTimes(1);
  expect(listChats).not.toHaveBeenCalled();
});

test("keeps an active Ticket failure when a Chat-only refresh succeeds, and recovers on retry", async () => {
  const client = createMockChatClient();
  const listAttentionChats = vi
    .spyOn(client, "listAttentionChats")
    .mockImplementation(attentionListing());
  const attentionRead = vi
    .spyOn(inboxClient, "attention")
    .mockRejectedValue(new Error("Inbox read failed"));

  const harness = renderAttentionHarness(client);
  await waitFor(() => expect(harness.read()?.loading).toBe(false));
  expect(harness.read()?.error?.title).toBe("Couldn't load the Inbox");

  listAttentionChats.mockImplementation(attentionListing(approvalSummary()));
  harness.rerender({
    workspaceChange: 0,
    inboxRevision: 0,
    chatRevision: 1,
    workspaceGeneration: 0,
  });
  await waitFor(() => expect(harness.read()?.waitingChats).toHaveLength(1));
  expect(harness.read()?.error?.title).toBe("Couldn't load the Inbox");

  attentionRead.mockRestore();
  act(() => harness.read()?.reload());
  await waitFor(() => expect(harness.read()?.error).toBeNull());
  expect(harness.read()?.entries).toHaveLength(2);
  expect(harness.read()?.waitingChats).toHaveLength(1);
});

test("Undo matching restores Needs you, mismatched transitions clear it and delete the Undo key", async () => {
  const reviewTimestamp = "2026-12-01T09:00:00Z";
  const restoredTransition: HistoryEntry = {
    kind: "status",
    from_value: "Done",
    to_value: "In review",
    timestamp: "2026-12-01T10:00:00Z",
    editing_agent: "local-person",
  };
  const reviewEntry = entry({
    id: 21,
    reference: "T-KQ1",
    title: "Undoable review",
    kind: "status",
    from_value: "In progress",
    to_value: "In review",
    timestamp: reviewTimestamp,
    editing_agent: "codex",
  });
  store = [reviewEntry];
  historyByRef["T-KQ1"] = [restoredTransition];
  reviewStates = [
    {
      reference: "T-KQ1",
      status: "In review",
      latest_status_change: restoredTransition,
      current_review_transition: restoredTransition,
      status_history_number: 50,
    },
  ];

  const harness = renderAttentionHarness();
  await waitFor(() => expect(harness.read()?.loading).toBe(false));
  expect(harness.read()?.needsCount).toBe(0);

  await expect(
    harness.read()?.restoreReview?.(reviewEntry, 49),
  ).rejects.toThrow("The Ticket changed again");
  expect(
    localStorage.getItem("ticketd.inbox-review-undo:workspace"),
  ).toBeNull();

  await act(async () => {
    await harness.read()?.restoreReview?.(reviewEntry, 50);
  });
  await waitFor(() => expect(harness.read()?.needsCount).toBe(1));
  expect(
    localStorage.getItem("ticketd.inbox-review-undo:workspace"),
  ).not.toBeNull();

  // A later status transition mismatches the saved Undo transition.
  reviewStates = [
    {
      reference: "T-KQ1",
      status: "In review",
      latest_status_change: {
        ...restoredTransition,
        timestamp: "2026-12-01T11:00:00Z",
      },
    },
  ];
  calls.length = 0;
  harness.rerender({
    workspaceChange: 1,
    inboxRevision: 0,
    chatRevision: 0,
    workspaceGeneration: 0,
  });
  await waitFor(() => expect(harness.read()?.needsCount).toBe(0));
  expect(
    localStorage.getItem("ticketd.inbox-review-undo:workspace"),
  ).toBeNull();

  calls.length = 0;
  harness.rerender({
    workspaceChange: 2,
    inboxRevision: 0,
    chatRevision: 0,
    workspaceGeneration: 0,
  });
  await waitFor(() =>
    expect(
      calls.filter((call) => call.command === "inbox_attention"),
    ).toHaveLength(1),
  );
  expect(calls.some((call) => call.command === "attachment_workspace_id")).toBe(
    false,
  );
});

test("ignores and removes legacy [] Undo keys without calling attachment_workspace_id", async () => {
  localStorage.setItem("ticketd.inbox-review-undo:legacy", "[]");
  writeReviewRestorations("empty-written", []);

  const harness = renderAttentionHarness();
  await waitFor(() => expect(harness.read()?.loading).toBe(false));

  expect(localStorage.getItem("ticketd.inbox-review-undo:legacy")).toBeNull();
  expect(
    localStorage.getItem("ticketd.inbox-review-undo:empty-written"),
  ).toBeNull();
  expect(calls.some((call) => call.command === "attachment_workspace_id")).toBe(
    false,
  );
});

test("Workspace restore immediately resets state to an empty loading snapshot", async () => {
  const client = createMockChatClient();
  vi.spyOn(client, "listAttentionChats").mockImplementation(
    attentionListing(approvalSummary()),
  );
  const due = "2020-01-01T00:00:00Z";
  store = [
    entry({
      id: 31,
      reference: "T-KQ1",
      kind: "reminder",
      to_value: due,
      timestamp: due,
    }),
  ];

  const harness = renderAttentionHarness(client);
  await waitFor(() => expect(harness.read()?.loading).toBe(false));
  expect(harness.read()?.needsCount).toBe(1);

  let resolveReplaced!: (value: InboxAttention) => void;
  vi.spyOn(inboxClient, "attention").mockReturnValueOnce(
    new Promise((resolve) => {
      resolveReplaced = resolve;
    }),
  );
  harness.rerender({
    workspaceChange: 0,
    inboxRevision: 0,
    chatRevision: 0,
    workspaceGeneration: 1,
  });

  const reset = harness.read()!;
  expect(reset.loading).toBe(true);
  expect(reset.entries).toEqual([]);
  expect(reset.waitingChats).toEqual([]);
  expect(reset.needsCount).toBe(0);
  expect(reset.error).toBeNull();

  await act(async () =>
    resolveReplaced({ entries: [], reviews: [], reminders: [] }),
  );
  await waitFor(() => expect(harness.read()?.loading).toBe(false));
});

test("snooze expiry updates needsCount on the minute tick with zero Ticket reads", async () => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date("2026-12-01T09:00:00Z"));
  const dueAt = "2026-12-01T09:00:30Z";
  store = [
    entry({
      id: 41,
      reference: "T-KQ1",
      title: "Snoozed reminder",
      kind: "reminder",
      from_value: "",
      to_value: dueAt,
      timestamp: "2026-12-01T08:00:00Z",
    }),
  ];
  reminderStates = [{ reference: "T-KQ1", due_at: dueAt }];

  const harness = renderAttentionHarness();
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(harness.read()?.loading).toBe(false);
  expect(harness.read()?.needsCount).toBe(0);

  calls.length = 0;
  await act(async () => {
    await vi.advanceTimersByTimeAsync(60_000);
  });
  expect(harness.read()?.needsCount).toBe(1);
  expect(
    calls.filter((call) => call.command === "inbox_attention"),
  ).toHaveLength(0);
});

test("archived Approval and Question in both lists and archived Failed each count once and clear on resolution", async () => {
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "arch-approval",
          title: "Archived approval",
          retention: "archived",
          activity: "waiting",
        }),
        items: [
          {
            id: "req-arch-approval",
            at: "2026-12-01T00:03:00Z",
            kind: "request",
            request: "approval",
            title: "Run check",
            state: "pending",
            options: [{ id: "allow", label: "Allow" }],
            free_text: false,
          },
        ],
        updated_at: "2026-12-01T00:03:00Z",
      },
      {
        chat: chatState({
          id: "arch-question",
          title: "Archived question",
          retention: "archived",
          activity: "waiting",
        }),
        items: [
          {
            id: "req-arch-question",
            at: "2026-12-01T00:02:00Z",
            kind: "request",
            request: "question",
            title: "Choose option",
            state: "pending",
            options: [{ id: "opt-1", label: "Option 1" }],
            free_text: false,
          },
        ],
        updated_at: "2026-12-01T00:02:00Z",
      },
      {
        chat: chatState({
          id: "arch-failed",
          title: "Archived failed",
          retention: "archived",
          activity: "idle",
          problem: { kind: "failed", title: "Failed", past: false },
        }),
        updated_at: "2026-12-01T00:01:00Z",
      },
    ],
  });

  const listChats = vi.spyOn(client, "listChats");
  const listAttentionChats = vi.spyOn(client, "listAttentionChats");
  const attention = await client.listAttentionChats();
  expect(attention.active.map((row) => row.id)).toEqual([
    "arch-approval",
    "arch-question",
  ]);
  expect(attention.archived.map((row) => row.id)).toEqual([
    "arch-approval",
    "arch-question",
    "arch-failed",
  ]);
  listAttentionChats.mockClear();

  let currentNeeds = 0;
  function NeedsCountSpy() {
    currentNeeds = useInboxAttention()?.needsCount ?? -1;
    return null;
  }
  function View({ revision }: { revision: number }) {
    return (
      <ChatClientContext value={client}>
        <ChatFeatureContext
          value={{
            overview: NO_CHAT_OVERVIEW,
            revision,
            openRequest: null,
            chatRequest: null,
            requestChat: vi.fn(),
          }}
        >
          <WorkspaceChangeProvider value={0}>
            <InboxAttentionProvider>
              <NeedsCountSpy />
              <Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />
            </InboxAttentionProvider>
          </WorkspaceChangeProvider>
        </ChatFeatureContext>
      </ChatClientContext>
    );
  }

  const { rerender } = render(<View revision={0} />);
  await screen.findByRole("button", { name: /^Archived approval/ });
  expect(listAttentionChats).toHaveBeenCalledTimes(1);
  expect(listChats).not.toHaveBeenCalled();
  expect(
    screen.getAllByRole("button", { name: /^Archived approval/ }),
  ).toHaveLength(1);
  expect(
    screen.getAllByRole("button", { name: /^Archived question/ }),
  ).toHaveLength(1);
  expect(
    screen.getAllByRole("button", { name: /^Archived failed/ }),
  ).toHaveLength(1);
  expect(currentNeeds).toBe(3);

  await client.answer("arch-approval", "req-arch-approval", {
    option_id: "allow",
  });
  rerender(<View revision={1} />);
  await waitFor(() =>
    expect(
      screen.queryByRole("button", { name: /^Archived approval/ }),
    ).toBeNull(),
  );
  expect(currentNeeds).toBe(2);

  await client.answer("arch-question", "req-arch-question", {
    option_id: "opt-1",
  });
  rerender(<View revision={2} />);
  await waitFor(() =>
    expect(
      screen.queryByRole("button", { name: /^Archived question/ }),
    ).toBeNull(),
  );
  expect(currentNeeds).toBe(1);
});

test("failed listAttentionChats preserves prior waiting state and recovers on retry without falling back to listChats", async () => {
  const client = createMockChatClient();
  const listChats = vi.spyOn(client, "listChats");
  const listAttentionChats = vi
    .spyOn(client, "listAttentionChats")
    .mockImplementation(attentionListing(approvalSummary()));

  const harness = renderAttentionHarness(client);
  await waitFor(() => expect(harness.read()?.loading).toBe(false));
  expect(harness.read()?.needsCount).toBe(1);
  expect(harness.read()?.waitingChats.map((row) => row.id)).toEqual([
    "chat-approval",
  ]);

  listAttentionChats.mockRejectedValueOnce(new Error("Attention read failed"));
  harness.rerender({
    workspaceChange: 0,
    inboxRevision: 0,
    chatRevision: 1,
    workspaceGeneration: 0,
  });
  await waitFor(() =>
    expect(harness.read()?.error?.title).toBe("Couldn't load waiting Chats"),
  );
  expect(harness.read()?.needsCount).toBe(1);
  expect(harness.read()?.waitingChats.map((row) => row.id)).toEqual([
    "chat-approval",
  ]);
  expect(listChats).not.toHaveBeenCalled();

  listAttentionChats.mockImplementation(attentionListing());
  act(() => harness.read()?.reload());
  await waitFor(() => expect(harness.read()?.error).toBeNull());
  expect(harness.read()?.needsCount).toBe(0);
  expect(harness.read()?.waitingChats).toEqual([]);
  expect(listChats).not.toHaveBeenCalled();
});

test("drops stale out-of-order reads and abandoned readLatest visits without pruning restorations", async () => {
  const staleEntry = entry({ id: 51, reference: "T-KQ1", title: "Stale" });
  const freshEntry = entry({ id: 52, reference: "T-KQ2", title: "Fresh" });
  const abandonedEntry = entry({
    id: 53,
    reference: "T-KQ3",
    title: "Abandoned",
  });
  let resolveInitial!: (value: InboxAttention) => void;
  let resolveFresh!: (value: InboxAttention) => void;
  let resolveAbandoned!: (value: InboxAttention) => void;
  vi.spyOn(inboxClient, "attention")
    .mockReturnValueOnce(
      new Promise((resolve) => {
        resolveInitial = resolve;
      }),
    )
    .mockReturnValueOnce(
      new Promise((resolve) => {
        resolveFresh = resolve;
      }),
    )
    .mockReturnValueOnce(
      new Promise((resolve) => {
        resolveAbandoned = resolve;
      }),
    );

  const harness = renderAttentionHarness();
  let latestWalk!: Promise<Attention>;
  await act(async () => {
    latestWalk = harness.read()!.readLatest!(() => true);
  });

  await act(async () => {
    resolveFresh({ entries: [freshEntry], reviews: [], reminders: [] });
    const walked = await latestWalk;
    expect(walked.entries.map((item) => item.id)).toEqual([52]);
  });
  expect(harness.read()?.entries.map((item) => item.id)).toEqual([52]);

  await act(async () => {
    resolveInitial({ entries: [staleEntry], reviews: [], reminders: [] });
    await Promise.resolve();
  });
  expect(harness.read()?.entries.map((item) => item.id)).toEqual([52]);

  writeReviewRestorations("workspace", [
    {
      id: 99,
      reference: "T-OLD",
      originalTimestamp: "2026-12-01T00:00:00Z",
      originalAgent: "codex",
      transition: {
        kind: "status",
        from_value: "In progress",
        to_value: "In review",
        timestamp: "2026-12-01T01:00:00Z",
        editing_agent: "local-person",
      },
    },
  ]);
  let visitActive = true;
  let abandonedWalk!: Promise<Attention>;
  await act(async () => {
    abandonedWalk = harness.read()!.readLatest!(() => visitActive);
  });
  visitActive = false;
  await act(async () => {
    resolveAbandoned({ entries: [abandonedEntry], reviews: [], reminders: [] });
    await abandonedWalk;
  });
  expect(harness.read()?.entries.map((item) => item.id)).toEqual([52]);
  expect(
    localStorage.getItem("ticketd.inbox-review-undo:workspace"),
  ).not.toBeNull();
});

test("an entry that arrives under the pointer waits behind a button in the header", async () => {
  store = [entry({ id: 1 })];
  const view = (revision: number) => (
    <Inbox revision={revision} select={vi.fn()} onBrowse={vi.fn()} />
  );
  const { rerender } = render(view(0));
  const first = await screen.findByText("Ticket 1");
  fireEvent.pointerEnter(first.closest(".inbox")!);

  store = [entry({ id: 2 }), ...store];
  rerender(view(1));
  const waiting = await screen.findByRole("button", {
    name: "Show 1 new item.",
  });
  expect(screen.queryByText("Ticket 2")).toBeNull();

  fireEvent.click(waiting);
  expect(await screen.findByText("Ticket 2")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Show 1 new item." })).toBeNull();
});

test("a pointer resting on the Inbox before it loads holds nothing back", async () => {
  store = [entry({ id: 1 })];
  const view = render(
    <Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />,
  );
  fireEvent.pointerEnter(view.container.querySelector(".inbox")!);
  expect(await screen.findByText("Ticket 1")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /new item/ })).toBeNull();
});

test("an open ticket keeps its row as updates arrive, and held ones stay held", async () => {
  store = [entry({ id: 1 })];
  const view = (revision: number) => (
    <InboxTriageProvider active>
      <Inbox revision={revision} select={vi.fn()} onBrowse={vi.fn()} />
    </InboxTriageProvider>
  );
  const { rerender } = render(view(0));
  const inbox = (await screen.findByText("Ticket 1")).closest(".inbox")!;
  fireEvent.pointerEnter(inbox);
  store = [entry({ id: 2 }), ...store];
  rerender(view(1));
  await screen.findByRole("button", { name: "Show 1 new item." });

  fireEvent.click(screen.getByRole("button", { name: /T-KQ1.*Ticket 1/ }));
  fireEvent.pointerLeave(inbox);
  expect(screen.queryByText("Ticket 2")).toBeNull();

  // A newer update of the open ticket takes over its row.
  store = [entry({ id: 3, reference: "T-KQ1", title: "Newer" }), ...store];
  rerender(view(2));
  fireEvent.click(
    await screen.findByRole("button", { name: "Show 2 new items." }),
  );
  const newer = await screen.findByText("Newer");
  expect(newer.closest(".inbox-entry")?.getAttribute("aria-current")).toBe(
    "true",
  );
});

test("a page is fifty rows, however many updates each row holds", async () => {
  store = Array.from({ length: 120 }, (_, i) =>
    entry({ id: 200 - i, reference: `T-KQ${i % 60}` }),
  );
  render(<Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />);
  await waitFor(() => expect(screen.getAllByRole("listitem")).toHaveLength(50));
  expect(screen.getByRole("heading", { name: /^Updates\s*120$/ })).toBeTruthy();
  fireEvent.click(
    screen.getByRole("button", { name: "Show 10 more Inbox entries" }),
  );
  await waitFor(() => expect(screen.getAllByRole("listitem")).toHaveLength(60));
});

test("a review receipt advances only to another review in its visible Plan group", async () => {
  const plan = {
    plan_id: "prints",
    plan_name: "Print collection",
    started_at: null,
    deferred_until: null,
  };
  const current = entry({
    id: 42,
    title: "Review the cover",
    to_value: "In review",
    review_cycle: { id: "cover-review", ...plan },
  });
  const older = entry({
    id: 43,
    title: "Review the paper",
    to_value: "In review",
    timestamp: hours(169),
    review_cycle: { id: "paper-review", ...plan },
  });
  store = [current, older];
  reviewStates = store.map((review) => ({
    reference: review.reference,
    status: "In review",
    latest_status_change: null,
    status_history_number: 2,
    current_review_entry_id: review.id,
  }));
  const record = ticketFor(current.reference, {
    title: current.title,
    status: "In review",
    status_history_number: 2,
  });
  vi.spyOn(client, "showTicket").mockResolvedValue(record);
  vi.spyOn(client, "changeTicket").mockResolvedValue({
    ...record,
    status: "Done",
    status_history_number: 3,
  });
  render(
    <TestReads primed={{ ticket: record }}>
      <InboxAttentionProvider revision={0}>
        <InboxTriageProvider active>
          <Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />
          <InboxTriageCard />
        </InboxTriageProvider>
      </InboxAttentionProvider>
    </TestReads>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Review" }));
  fireEvent.click(
    await screen.findByRole("button", { name: /T-KQ42.*Review the cover/ }),
  );
  const triage = within(
    await screen.findByRole("region", { name: "Inbox triage" }),
  );
  fireEvent.click(await triage.findByRole("button", { name: "Move to Done" }));
  expect(await triage.findByText("Moved to Done")).toBeTruthy();
  expect(triage.queryByRole("button", { name: "Next review" })).toBeNull();
});

test("Plan reviews share one attention row and older reviews stay closed until opened", async () => {
  const user = userEvent.setup();
  const select = vi.fn();
  store = [
    entry({
      id: -1,
      title: "Choose the cover",
      to_value: "In review",
      review_cycle: {
        id: "one",
        plan_id: "prints",
        plan_name: "Print collection",
        started_at: null,
        deferred_until: null,
      },
    }),
    entry({
      id: -2,
      title: "Describe the lettering",
      to_value: "In review",
      review_cycle: {
        id: "two",
        plan_id: "prints",
        plan_name: "Print collection",
        started_at: null,
        deferred_until: null,
      },
    }),
    entry({
      id: -3,
      title: "Compare the paper",
      to_value: "In review",
      timestamp: hours(169),
      review_cycle: {
        id: "three",
        plan_id: null,
        plan_name: null,
        started_at: null,
        deferred_until: null,
      },
    }),
  ];
  reviewStates = store.slice(0, 2).map((review) => ({
    reference: review.reference,
    status: "In review",
    latest_status_change: null,
    status_history_number: 2,
    current_review_entry_id: review.id,
  }));
  vi.spyOn(client, "showTicket").mockImplementation(async (reference) =>
    ticketFor(reference, { status: "In review", status_history_number: 2 }),
  );
  const openPlan = vi.fn();
  render(
    <PlanNavigation value={openPlan}>
      <Inbox revision={0} select={select} onBrowse={vi.fn()} />
    </PlanNavigation>,
    { wrapper: TestReads },
  );
  const needs = within(
    await screen.findByRole("region", { name: /^Needs you\s*1$/ }),
  );
  expect(needs.getByText("Print collection")).toBeTruthy();
  expect(screen.queryByText("Choose the cover")).toBeNull();
  fireEvent.contextMenu(needs.getByText("Print collection"));
  const menu = within(
    await screen.findByRole("menu", {
      name: "Print collection review actions",
    }),
  );
  expect(menu.getByRole("menuitem", { name: "Move all to Done" })).toBeTruthy();
  await user.click(menu.getByRole("menuitem", { name: "Open Plan" }));
  expect(openPlan).toHaveBeenCalledWith("prints");
  const review = needs.getByRole("button", { name: "Review" });
  review.focus();
  await user.keyboard("{Enter}");
  expect(review.getAttribute("aria-expanded")).toBe("true");
  const members = within(
    screen.getByRole("list", { name: "Print collection" }),
  );
  expect(members.getByText("Choose the cover", { exact: false })).toBeTruthy();
  expect(members.getAllByRole("button", { name: "Open ticket" })).toHaveLength(
    2,
  );
  const older = screen.getByRole("button", {
    name: "Reviews older than seven days",
  });
  expect(older.getAttribute("aria-expanded")).toBe("false");
  older.focus();
  await user.keyboard("{Enter}");
  expect(screen.getByText("Compare the paper")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Dismiss all" })).toBeTruthy();

  const reference = store[0]!.reference;
  const next = store[1]!.reference;
  const change = vi
    .spyOn(client, "changeTicket")
    .mockRejectedValueOnce(
      new BridgeFailure("project_archived", "The Project is archived."),
    )
    .mockResolvedValueOnce(
      ticketFor(reference, { status: "Done", status_history_number: 3 }),
    )
    .mockResolvedValueOnce(
      ticketFor(reference, { status: "In review", status_history_number: 4 }),
    );
  async function moveMember() {
    fireEvent.contextMenu(
      members.getByText("Choose the cover", { exact: false }),
    );
    const move = await screen.findByRole("menuitem", { name: "Move to Done" });
    await waitFor(() => expect(move.getAttribute("aria-disabled")).toBeNull());
    await user.click(move);
  }
  await moveMember();
  expect(await screen.findByText(/The Project is archived/)).toBeTruthy();
  expect(select).not.toHaveBeenCalled();
  await moveMember();
  await waitFor(() => expect(select).toHaveBeenCalledWith(next));
  await user.click(await screen.findByRole("button", { name: "Undo" }));
  await waitFor(() =>
    expect(change).toHaveBeenLastCalledWith(
      reference,
      {
        status: "In review",
        expected_status: "Done",
        expected_status_history_number: 3,
      },
      expect.any(String),
    ),
  );
});

test("a step of your own that is no review says where it is and offers no answers", async () => {
  const mine = entry({
    id: 44,
    title: "Publish the release notes",
    from_value: "In progress",
    to_value: "In progress",
    to_project_status: { id: "publish", name: "Publish", color: "teal" },
    editing_agent: "Codex",
    review_cycle: {
      id: "publish",
      plan_id: null,
      plan_name: null,
      started_at: null,
      deferred_until: null,
    },
  });
  store = [mine];
  reviewStates = [
    {
      reference: mine.reference,
      status: "In progress",
      latest_status_change: null,
      status_history_number: 2,
      current_review_entry_id: mine.id,
    },
  ];
  render(<Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />);
  const row = await screen.findByRole("button", {
    name: /T-KQ44.*Publish the release notes/,
  });
  expect(row.textContent).toContain("moved it to Publish, waiting for you");
  expect(screen.getByRole("button", { name: "Open" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Review" })).toBeNull();
  fireEvent.contextMenu(row);
  await screen.findByRole("menu", { name: "T-KQ44 actions" });
  for (const name of ["Move to Done", "Accept", "Ask for a change"]) {
    expect(screen.queryByRole("menuitem", { name })).toBeNull();
    expect(screen.queryByRole("button", { name })).toBeNull();
  }
});

test("a question says who asks and opens its ticket to be answered", async () => {
  needsInfo = [
    {
      id: "asked",
      reference: "T-KQ9",
      title: "Missing file name",
      visit: "waiting",
      since: "2026-12-01T09:00:00Z",
      question: "Which version of Windows is it?",
      asked_by: "Tess",
    },
  ];
  const select = vi.fn();
  render(<Inbox revision={0} select={select} onBrowse={vi.fn()} />);
  const row = await screen.findByRole("button", {
    name: /T-KQ9.*Missing file name/,
  });
  expect(row.textContent).toContain("Tess: Which version of Windows is it?");
  fireEvent.click(screen.getByRole("button", { name: "Answer T-KQ9" }));
  expect(select).toHaveBeenCalledWith("T-KQ9");
});
