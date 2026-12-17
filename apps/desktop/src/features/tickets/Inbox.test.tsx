import {
  ChatClientContext,
  chatSummarySchema,
  type TranscriptItem,
} from "@/features/chats/client";
import { inboxClient } from "@/lib/api/inbox";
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
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, vi, test, expect } from "vitest";
import type { PlaceStore } from "@/app/navigation";
import { Inbox } from "./Inbox";
import { InboxAttentionProvider } from "./inbox-attention";
import { useInboxAttention } from "./use-inbox-attention";
import { InboxTriageContext } from "./inbox-triage-context";
import type { Entry } from "./inboxModel";
import { DocumentNavigation } from "@/features/documents/navigation";
import { TestReads } from "@/lib/workspace-reads/testing";
import { setPreference } from "@/lib/preferences";
import userEvent from "@testing-library/user-event";

window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

const hours = (n: number) => new Date(Date.now() - n * 3600000).toISOString();

let store: Entry[] = [];
let pendingTags: {
  record_kind: "document" | "attachment_tags";
  record_id: string;
  title: string;
}[] = [];
let attachmentTags: string[] = [];
const calls: { command: string; args: Record<string, unknown> }[] = [];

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
    if (command === "reminder")
      return (
        store.find(
          (e) => e.reference === args.reference && e.kind === "reminder",
        )?.to_value ?? null
      );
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
  vi.restoreAllMocks();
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

/** The Inbox reads Chats once per retention it lists: active, then archived. */
function listing(...summaries: ReturnType<typeof approvalSummary>[]) {
  return async (scope: string) =>
    summaries.filter((summary) => summary.retention === scope);
}

test("a Chat entry reads like its Chats row and keeps Chat read and open actions", async () => {
  const client = createMockChatClient();
  vi.spyOn(client, "listChats").mockImplementation(listing(approvalSummary()));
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
  vi.spyOn(client, "listChats").mockImplementation(listing(approvalSummary()));
  const markRead = vi.spyOn(client, "markRead").mockResolvedValue();
  const markUnread = vi.spyOn(client, "markUnread").mockResolvedValue();
  render(chatInbox(client));
  fireEvent.click(
    await screen.findByRole("button", { name: "Mark Run checks read" }),
  );
  await waitFor(() => expect(markRead).toHaveBeenCalledWith("chat-approval"));
  expect(markUnread).not.toHaveBeenCalled();
});

test("a held waiting Chat that resumed reads as read from the live Chat list", async () => {
  store = [];
  const client = createMockChatClient();
  const listChats = vi
    .spyOn(client, "listChats")
    .mockImplementation(listing(approvalSummary()));
  const { rerender } = render(chatInbox(client, 0, true));
  const row = await screen.findByRole("button", { name: /^Run checks/ });
  act(() => row.focus());
  expect(screen.getByRole("button", { name: "Mark all read" })).toBeTruthy();

  // Approved: the Chat works again and has been seen, so it left waiting.
  const resumed = chatSummarySchema.parse({
    ...approvalSummary(),
    activity: "working",
    needs_you: false,
    status: { rank: "working", unseen: false, word: "Working" },
  });
  listChats.mockImplementation(listing(resumed));
  rerender(chatInbox(client, 1, true));
  // The row is held, but its read state follows the live summary.
  await screen.findByRole("button", { name: "Mark Run checks unread" });
  expect(screen.queryByRole("button", { name: "Mark all read" })).toBeNull();
});

test("a failed Chat refresh keeps waiting Chats visible while new reminders arrive", async () => {
  const client = createMockChatClient();
  const listChats = vi
    .spyOn(client, "listChats")
    .mockImplementation(listing(approvalSummary()));
  const view = (revision: number, workspaceGeneration = 0) => (
    <ChatClientContext value={client}>
      <ChatFeatureContext
        value={{
          overview: NO_CHAT_OVERVIEW,
          revision,
          workspaceGeneration,
          openRequest: null,
          chatRequest: null,
          requestChat: vi.fn(),
        }}
      >
        <Inbox revision={0} select={vi.fn()} onBrowse={vi.fn()} />
      </ChatFeatureContext>
    </ChatClientContext>
  );
  const { rerender } = render(view(0));
  await screen.findByRole("button", { name: /^Run checks/ });

  listChats.mockRejectedValue(new Error("Chat read failed"));
  store.push(
    entry({
      id: 3,
      title: "New reminder",
      kind: "reminder",
      to_value: hours(1),
    }),
  );
  rerender(view(1));
  expect(await screen.findByText("New reminder")).toBeTruthy();
  expect(screen.getByRole("button", { name: /^Run checks/ })).toBeTruthy();
  expect(await screen.findByText("Couldn't load waiting Chats.")).toBeTruthy();

  listChats.mockImplementation(listing());
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await waitFor(() =>
    expect(screen.queryByRole("button", { name: /^Run checks/ })).toBeNull(),
  );
  expect(screen.queryByText("Couldn't load waiting Chats.")).toBeNull();

  listChats.mockImplementation(listing(approvalSummary()));
  rerender(view(2));
  await screen.findByRole("button", { name: /^Run checks/ });
  vi.spyOn(inboxClient, "list").mockRejectedValue(
    new Error("Inbox read failed"),
  );
  rerender(view(3, 1));
  expect(screen.queryByRole("button", { name: /^Run checks/ })).toBeNull();
  expect(await screen.findByText("Couldn't load the Inbox.")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /^Run checks/ })).toBeNull();
});

test("a failing navigation refresh settles the Inbox while its first read is pending", async () => {
  let finishInitial!: (entries: Entry[]) => void;
  const list = vi
    .spyOn(inboxClient, "list")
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

  await act(async () => finishInitial([]));
  expect(screen.getByText(title)).toBeTruthy();
  list.mockRestore();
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

test("right-clicking a row opens its menu: Open, mark as read, Copy reference", async () => {
  const select = vi.fn();
  const writeText = vi.fn(async () => {});
  Object.defineProperty(navigator, "clipboard", {
    value: { writeText },
    configurable: true,
  });
  render(<Inbox revision={0} select={select} onBrowse={vi.fn()} />);
  const row = await screen.findByRole("button", { name: /T-KQ1.*First/ });
  fireEvent.contextMenu(row);
  const menu = await screen.findByRole("menu", { name: "T-KQ1 actions" });
  expect(within(menu).getByRole("menuitem", { name: /^Open/ })).toBeTruthy();
  // Only reminders snooze.
  expect(within(menu).queryByRole("menuitem", { name: /Snooze/ })).toBeNull();
  fireEvent.click(
    within(menu).getByRole("menuitem", { name: /^Copy reference/ }),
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
  fireEvent.keyDown(trigger, { key: "ArrowRight" });
  fireEvent.click(await screen.findByRole("menuitem", { name: /^In 1 hour/ }));
  await waitFor(() =>
    expect(calls.some((c) => c.command === "set_reminder")).toBe(true),
  );
  expect(store[0]!.read).toBe(false);
});
