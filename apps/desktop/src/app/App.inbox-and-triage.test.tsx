// @vitest-environment jsdom
import { vi } from "vitest";

vi.mock(
  "@/lib/feature-availability",
  async () => (await import("./app-test-mocks")).graphAvailability,
);
vi.mock(
  "@tauri-apps/api/core",
  async () => (await import("./app-test-mocks")).tauriCoreMock,
);
vi.mock("@/lib/sync-api", async (original) => ({
  ...(await original<typeof import("@/lib/sync-api")>()),
  onSyncStatus: (await import("./app-test-mocks")).onSyncStatusMock,
}));
vi.mock("@/features/tickets/DependencyGraph", () => ({ default: () => null }));
vi.mock(
  "@/components/layout/launch",
  async () => (await import("./app-test-mocks")).launchMock,
);
vi.mock(
  "@uiw/react-codemirror",
  async () => (await import("./app-test-mocks")).codeMirrorMock,
);

import { githubIntegration } from "@/test/source-fixtures";
import {
  reportWorkspaceFailure,
  clearWorkspaceFailure,
} from "@/lib/workspace-state";
import {
  act,
  cleanup,
  fireEvent,
  render,
  waitFor,
  screen,
  within,
} from "@testing-library/react";
import { expect, test } from "vitest";
import userEvent from "@testing-library/user-event";
import { App } from "@/app/App";
import * as changeSignals from "@/lib/workspace-reads/change-signal";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { MotionProvider } from "@/components/ui/motion";
import {
  attachmentBrowseFixture,
  bridgeDefault,
  mockFileViewReads,
} from "@/test/bridge-defaults";
import { freezeMotionClock } from "@/test/motion-clock";
import { EXIT_MS, SETTLED_MS } from "@/test/motion-testbed";
import { applyTokens } from "@/test/motion-tokens";
import {
  bridge,
  bulkTicket,
  openLinkedTicketFromHeader,
  renderBulk,
  setupAppTestLifecycle,
  viewportState,
  openFiles,
} from "./app-test-harness";

setupAppTestLifecycle();

test("Documents folds local search in its header and navigates one row stop without replacing the reader metadata", async () => {
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ documentsView: "recent" }),
  );
  const docs = [
    {
      id: "guide",
      title: "Reader guide",
      body: "Keep this paragraph.",
      created_at: "2026-11-01T00:00:00Z",
      updated_at: "2026-11-01T00:00:00Z",
      trashed: false,
    },
    {
      id: "spec",
      title: "Reader spec",
      body: "The next paragraph.",
      created_at: "2026-11-02T00:00:00Z",
      updated_at: "2026-11-02T00:00:00Z",
      trashed: false,
    },
  ];
  bridge.invoke.mockImplementation(
    (command: string, args: { id?: string; query?: string }) => {
      if (command === "recent_documents" || command === "all_documents")
        return docs.map((doc) => ({
          id: doc.id,
          heading: doc.title,
          updated_at: doc.updated_at,
        }));
      if (command === "search_documents")
        return docs
          .filter((doc) => doc.title.includes(args.query ?? ""))
          .map((doc) => ({
            id: doc.id,
            heading: doc.title,
            updated_at: doc.updated_at,
          }));
      if (command === "open_document" || command === "show_document")
        return docs.find((doc) => doc.id === args.id);
      if (command === "document_tags") return [];
      if (command === "document_version")
        return [docs.find((doc) => doc.id === args.id)?.updated_at, false];
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Documents" }));
  const first = await screen.findByRole("button", { name: "Reader guide" });
  const navigator = first.closest(".documents-list-view")!;
  const header = within(navigator as HTMLElement)
    .getByRole("heading", { name: "Documents" })
    .closest("header")!;
  expect(within(navigator as HTMLElement).queryByRole("searchbox")).toBeNull();
  fireEvent.click(
    within(header).getByRole("button", { name: "Search Documents" }),
  );
  const search = within(header).getByRole("searchbox", {
    name: "Search Documents",
  });
  fireEvent.change(search, { target: { value: "spec" } });
  expect(
    await screen.findByRole("button", { name: "Reader spec" }),
  ).toBeTruthy();
  fireEvent.keyDown(search, { key: "Escape" });
  expect(within(header).queryByRole("searchbox")).toBeNull();
  const rows = await within(navigator as HTMLElement).findAllByRole("button", {
    name: /^Reader (guide|spec)$/,
  });
  expect(rows.filter((row) => row.tabIndex === 0)).toHaveLength(1);
  rows[0]!.focus();
  fireEvent.keyDown(rows[0]!, { key: "j" });
  expect(document.activeElement).toBe(rows[1]);
  fireEvent.keyDown(rows[1]!, { key: "Enter" });
  expect(
    await screen.findByRole("heading", { name: "Reader spec" }),
  ).toBeTruthy();
  expect(
    within(navigator as HTMLElement)
      .getByRole("heading", { name: "Documents" })
      .closest("header"),
  ).toBe(header);
  fireEvent.keyDown(rows[1]!, { key: "/" });
  expect(within(header).getByRole("searchbox")).toBeTruthy();
  fireEvent.keyDown(within(header).getByRole("searchbox"), {
    key: "k",
    ctrlKey: true,
  });
  const palette = await screen.findByRole("dialog");
  expect(within(palette).getByRole("combobox")).toBeTruthy();
  fireEvent.keyDown(within(palette).getByRole("combobox"), { key: "Escape" });
  fireEvent.keyDown(within(header).getByRole("searchbox"), { key: "Escape" });
  const metadata = screen.getByRole("status", {
    name: "Document sync status",
  }).parentElement;
  fireEvent.keyDown(document.body, { key: "e" });
  expect(
    await screen.findByRole("group", { name: "Edit controls" }),
  ).toBeTruthy();
  expect(
    screen.getByRole("status", { name: "Document sync status" }).parentElement,
  ).toBe(metadata);
  fireEvent.click(screen.getByRole("button", { name: "Done editing" }));
  rows[1]!.focus();
  fireEvent.keyDown(rows[1]!, { key: "Escape" });
  await vi.waitFor(() =>
    expect(screen.queryByRole("heading", { name: "Reader spec" })).toBeNull(),
  );
  expect(
    within(navigator as HTMLElement).getByRole("button", {
      name: "Reader spec",
    }),
  ).toBe(rows[1]);
});

test("Documents keeps pin grouping under keyboard focus, exposes exact times and restores a linked Plan Document", async () => {
  const timestamp = "2026-11-01T09:30:00Z";
  let pinned = false;
  let trashed = true;
  const stored = () => ({
    id: "linked-guide",
    title: "Linked guide",
    body: "A reusable guide.",
    created_at: timestamp,
    updated_at: timestamp,
    trashed,
  });
  const summary = {
    id: "linked-guide",
    heading: "Linked guide",
    updated_at: timestamp,
  };
  const other = {
    id: "other-guide",
    heading: "Other guide",
    updated_at: timestamp,
  };
  bridge.invoke.mockImplementation(
    (
      command: string,
      args: { id?: string; pinned?: boolean; trashed?: boolean },
    ) => {
      if (command === "list_plans")
        return [{ id: "guide-plan", name: "Guide launch", archived: false }];
      if (command === "recent_documents")
        return trashed ? [other] : [other, summary];
      if (command === "trashed_documents") return trashed ? [summary] : [];
      if (command === "pinned_documents") return pinned ? [summary] : [];
      if (command === "set_document_pin") {
        pinned = args.pinned ?? false;
        return null;
      }
      if (command === "set_document_trashed") {
        trashed = args.trashed ?? false;
        return stored();
      }
      if (command === "open_document" || command === "show_document")
        return stored();
      if (command === "document_version") return [timestamp, trashed];
      if (command === "document_tags") return [];
      if (command === "document_row" && args.id === summary.id)
        return {
          ...summary,
          plans: [
            {
              id: "guide-plan",
              name: "Guide launch",
              archived: false,
              spec: false,
            },
          ],
          tickets: [],
          tags: [],
        };
      if (command === "show_plan")
        return {
          plan: {
            id: "guide-plan",
            name: "Guide launch",
            archived: false,
            spec_document_id: null,
          },
          counts: {
            todo: 0,
            in_progress: 0,
            in_review: 0,
            done: 0,
            canceled: 0,
          },
          members: [],
          documents: [{ ...summary, trashed: false }],
        };
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Documents" }));
  await screen.findByRole("button", { name: "Search Documents" });
  const list = () =>
    within(document.querySelector<HTMLElement>(".documents-list-view")!);
  fireEvent.pointerDown(
    await list().findByRole("button", { name: /^Display/ }),
    {
      button: 0,
      ctrlKey: false,
    },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: /^Trash/ }));
  fireEvent.click(await screen.findByRole("button", { name: "Linked guide" }));
  expect(
    await screen.findByRole("heading", { name: "Linked guide" }),
  ).toBeTruthy();
  expect(screen.getByRole("button", { name: "Edit" })).toHaveProperty(
    "disabled",
    true,
  );
  const reader = screen
    .getByRole("heading", { name: "Linked guide" })
    .closest("article")!;
  const linked = within(reader).getByRole("complementary", {
    name: "Document details",
  });
  expect(
    await within(linked).findByRole("heading", { name: "Linked" }),
  ).toBeTruthy();
  expect(
    await within(linked).findByRole("button", { name: /Guide launch/ }),
  ).toBeTruthy();
  fireEvent.click(within(reader).getByRole("button", { name: "Restore" }));
  await vi.waitFor(() =>
    expect(screen.getByRole("button", { name: "Edit" })).toHaveProperty(
      "disabled",
      false,
    ),
  );
  fireEvent.click(list().getByRole("button", { name: "Back to Documents" }));
  fireEvent.click(await screen.findByRole("radio", { name: "Recent" }));
  // Release the navigator's held browse rows after restoring from Trash.
  act(() =>
    within(reader).getByRole("button", { name: "Document actions" }).focus(),
  );
  const row = await screen.findByRole("button", { name: "Linked guide" });
  const navigator = row.closest(".documents-list-view") as HTMLElement;
  const order = () =>
    within(navigator)
      .getAllByRole("button", { name: /^(Other|Linked) guide$/ })
      .map((button) => button.textContent);
  expect(order()).toEqual(["Other guide", "Linked guide"]);
  row.focus();
  fireEvent.keyDown(row, { key: "p" });
  await vi.waitFor(() =>
    expect(
      within(navigator)
        .getByRole("button", { name: "Unpin Linked guide" })
        .getAttribute("aria-pressed"),
    ).toBe("true"),
  );
  expect(order()).toEqual(["Other guide", "Linked guide"]);
  fireEvent.keyDown(row, { key: "ArrowRight" });
  expect(document.activeElement?.tagName).toBe("TIME");
  expect(await screen.findByRole("tooltip")).toHaveProperty(
    "textContent",
    new Date(timestamp).toLocaleString(undefined, {
      dateStyle: "medium",
      timeStyle: "short",
    }),
  );
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  expect(document.activeElement).toBe(row);
  act(() => screen.getByRole("button", { name: "Document actions" }).focus());
  await vi.waitFor(() =>
    expect(order()).toEqual(["Linked guide", "Other guide"]),
  );
  fireEvent.click(within(linked).getByRole("button", { name: /Guide launch/ }));
  expect(
    await screen.findByRole("heading", { name: "Guide launch" }),
  ).toBeTruthy();
});

test("Inbox and Chats share one fresh summary pass across Files visits", async ({
  onTestFinished,
}) => {
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient, chatState } =
    await import("@/features/chats/mock-client");
  const ids = Array.from({ length: 100 }, (_, index) => `sample-${index}`);
  const client = createMockChatClient({
    chats: ids.map((id, index) => {
      const at = new Date(
        Date.UTC(2026, 11, 1, 0, 0, 99 - index),
      ).toISOString();
      const approval = index === 10;
      return {
        chat: chatState({
          id,
          title: index === 0 ? "First title" : `Chat ${index}`,
          retention: index < 10 ? "active" : "archived",
          ...(approval && { activity: "waiting" }),
          links: [
            {
              kind: "ticket",
              id: `ticket-${index}`,
              reference: `T-C${index}`,
              title: `Ticket ${index}`,
              status: "Todo",
            },
          ],
        }),
        created_at: at,
        updated_at: at,
        items: [
          ...Array.from({ length: approval ? 49 : 50 }, (_, turn) => ({
            id: `reply-${turn}`,
            at,
            kind: "response" as const,
            text: `Reply ${turn}`,
            state: "complete" as const,
          })),
          ...(approval
            ? [
                {
                  id: "approval",
                  at,
                  kind: "request" as const,
                  request: "approval" as const,
                  title: "Run check",
                  state: "pending" as const,
                  options: [{ id: "allow", label: "Allow" }],
                  free_text: false,
                },
              ]
            : []),
        ],
      };
    }),
  });
  const token = vi.spyOn(bridge.token, "next").mockReturnValue(1);
  onTestFinished(() => {
    token.mockRestore();
  });
  bridge.invoke.mockImplementation(bridgeDefault);
  const readFresh = client.listAttentionChats.bind(client);
  const attention = vi.spyOn(client, "listAttentionChats");
  const list = vi.spyOn(client, "listChats");
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  fireEvent.click(await screen.findByRole("button", { name: /^Chats(?:,|$)/ }));
  const original = await screen.findByRole("button", { name: /^First title,/ });
  const pane = screen.getByRole("region", { name: "Chat list" });
  const rowIds = () =>
    Array.from(pane.querySelectorAll("[data-chat-id]"), (row) =>
      row.getAttribute("data-chat-id"),
    );
  expect(rowIds()).toEqual([ids[10], ...ids.slice(0, 10)]);
  expect(
    screen.getByRole("button", { name: "Inbox, 1 needs you" }),
  ).toBeTruthy();
  await openFiles();
  await screen.findByRole("region", { name: "Files" });
  expect(original.closest("[hidden]")).toBeTruthy();

  async function changeTitle(title: string) {
    attention.mockClear();
    list.mockClear();
    bridge.invoke.mockClear();
    await act(async () => client.patch(ids[0]!, { title }));
    expect(attention).toHaveBeenCalledTimes(1);
    expect(list).not.toHaveBeenCalled();
    const commands = bridge.invoke.mock.calls.map(([command]) => command);
    expect(commands).not.toContain("inbox_attention");
    expect(commands).not.toContain("current_work_attachments");
  }

  await changeTitle("Second title");
  type Summaries = Awaited<ReturnType<typeof readFresh>>;
  let finish!: (rows: Summaries) => void;
  const pending = new Promise<Summaries>((resolve) => {
    finish = resolve;
  });
  attention.mockReturnValueOnce(pending);
  await changeTitle("Latest title");
  fireEvent.click(screen.getByRole("button", { name: /^Chats(?:,|$)/ }));
  expect(screen.getByRole("button", { name: /^Second title,/ })).toBeTruthy();
  expect(attention).toHaveBeenCalledTimes(1);
  await act(async () => finish(await readFresh()));
  await screen.findByRole("button", { name: /^Latest title,/ });
  expect(attention).toHaveBeenCalledTimes(1);
  expect(list).not.toHaveBeenCalled();
  expect(rowIds()).toEqual([ids[10], ...ids.slice(0, 10)]);
  await changeTitle("Visible update");
  await screen.findByRole("button", { name: /^Visible update,/ });

  fireEvent.click(within(pane).getByRole("button", { name: /^Chat 1,/ }));
  await screen.findByRole("heading", { name: "Chat 1" });
  await act(async () =>
    client.patch(ids[1]!, { title: "Second Chat updated" }),
  );
  await screen.findByRole("heading", { name: "Second Chat updated" });

  attention.mockClear();
  list.mockClear();
  fireEvent.keyDown(within(pane).getByRole("button", { name: "Chats" }), {
    key: "ArrowDown",
  });
  fireEvent.click(
    await screen.findByRole("menuitemradio", { name: "Archived Chats" }),
  );
  expect(rowIds()).toEqual(ids.slice(10));
  expect(attention).not.toHaveBeenCalled();
  expect(list).not.toHaveBeenCalled();
});

test("returning to a minimized window refreshes dirty Chat summaries once", async ({
  onTestFinished,
}) => {
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient, chatState } =
    await import("@/features/chats/mock-client");
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({ id: "minimized", title: "Before minimize" }),
        items: [],
      },
    ],
  });
  const signal = vi
    .spyOn(changeSignals, "pollWorkspaceChanges")
    .mockReturnValue(fakeChangeSignal());
  const visibility = vi
    .spyOn(document, "visibilityState", "get")
    .mockReturnValue("visible");
  onTestFinished(() => {
    signal.mockRestore();
    visibility.mockRestore();
  });
  const summaries = vi.spyOn(client, "listAttentionChats");
  bridge.invoke.mockImplementation(bridgeDefault);
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  fireEvent.click(await screen.findByRole("button", { name: /^Chats(?:,|$)/ }));
  await screen.findByRole("button", { name: /^Before minimize,/ });
  summaries.mockClear();
  function setVisibility(state: DocumentVisibilityState) {
    visibility.mockReturnValue(state);
    fireEvent(document, new Event("visibilitychange"));
  }
  setVisibility("hidden");
  await act(async () =>
    client.patch("minimized", { title: "While minimized" }),
  );
  await act(async () => client.patch("minimized", { title: "Latest title" }));
  expect(summaries).not.toHaveBeenCalled();
  setVisibility("visible");
  await screen.findByRole("button", { name: /^Latest title,/ });
  expect(summaries).toHaveBeenCalledTimes(1);
  setVisibility("hidden");
  setVisibility("visible");
  expect(summaries).toHaveBeenCalledTimes(1);
});

test("a linked Ticket refresh supersedes an in-flight Chat overview read", async ({
  onTestFinished,
}) => {
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient, chatState } =
    await import("@/features/chats/mock-client");
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "linked",
          title: "Linked Chat",
          links: [
            {
              kind: "ticket",
              id: "1",
              reference: "T-KQ1",
              title: "Linked Ticket",
              status: "Todo",
            },
          ],
        }),
      },
    ],
  });
  const original = await client.listAttentionChats();
  let finish!: (rows: typeof original) => void;
  const pending = new Promise<typeof original>((resolve) => {
    finish = resolve;
  });
  const read = vi.spyOn(client, "listAttentionChats");
  const list = vi.spyOn(client, "listChats");
  const signal = fakeChangeSignal();
  const poll = vi
    .spyOn(changeSignals, "pollWorkspaceChanges")
    .mockReturnValue(signal);
  onTestFinished(() => {
    poll.mockRestore();
  });
  bridge.invoke.mockImplementation(bridgeDefault);
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Chats" }));
  const row = await screen.findByRole("button", { name: /^Linked Chat,/ });
  const ticketStatus = () =>
    row.querySelector("[data-status]")?.getAttribute("data-status");
  expect(ticketStatus()).toBe("Todo");

  read.mockClear();
  read.mockReturnValueOnce(pending);
  await act(async () => client.patch("linked", { title: "Linked Chat" }));
  expect(read).toHaveBeenCalledTimes(1);

  read.mockResolvedValue({
    ...original,
    active: original.active.map((chat) => ({
      ...chat,
      tickets: [{ reference: "T-KQ1", status: "In review" }],
    })),
  });
  // The linked Ticket moves behind the desktop without a Chat overview event.
  await act(async () => signal.change());
  expect(ticketStatus()).toBe("In review");
  expect(read).toHaveBeenCalledTimes(2);
  await act(async () => finish(original));
  expect(ticketStatus()).toBe("In review");
  expect(list).not.toHaveBeenCalled();
});

test("Chats distinguishes an unknown list from empty and keeps known rows after a failed refresh", async ({
  onTestFinished,
}) => {
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient, chatState } =
    await import("@/features/chats/mock-client");
  const client = createMockChatClient({
    chats: [{ chat: chatState({ id: "known", title: "Known Chat" }) }],
  });
  const read = client.listAttentionChats.bind(client);
  let release!: () => void;
  const waiting = new Promise<void>((resolve) => {
    release = resolve;
  });
  const list = vi
    .spyOn(client, "listAttentionChats")
    .mockImplementation(async () => {
      await waiting;
      throw new Error("Synthetic initial Chat read failure");
    });
  // Keep the shared Workspace poll from consuming the one-shot refresh failure.
  const poll = vi
    .spyOn(changeSignals, "pollWorkspaceChanges")
    .mockReturnValue(fakeChangeSignal());
  onTestFinished(() => {
    poll.mockRestore();
  });
  bridge.invoke.mockImplementation(bridgeDefault);
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Chats" }));
  const pane = screen.getByRole("region", { name: "Chat list" });
  expect(
    within(pane).getByRole("status", { name: "Loading Chats" }),
  ).toBeTruthy();
  expect(within(pane).queryByText("0")).toBeNull();
  expect(within(pane).queryByText("No Chats yet")).toBeNull();
  await act(async () => release());
  expect(
    await within(pane).findByRole("button", { name: "Retry" }),
  ).toBeTruthy();
  expect(within(pane).queryByText("0")).toBeNull();
  list.mockImplementation(read);
  fireEvent.click(within(pane).getByRole("button", { name: "Retry" }));
  expect(
    await within(pane).findByRole("button", { name: /Known Chat,/ }),
  ).toBeTruthy();
  expect(within(within(pane).getByRole("banner")).getByText("1")).toBeTruthy();
  list.mockRejectedValueOnce(new Error("Synthetic read failure"));
  await act(async () => client.patch("known", { title: "Known Chat" }));
  expect(
    await within(pane).findByRole("button", { name: "Retry" }),
  ).toBeTruthy();
  expect(
    within(pane).getByRole("button", { name: /Known Chat,/ }),
  ).toBeTruthy();
  expect(within(within(pane).getByRole("banner")).getByText("1")).toBeTruthy();
  fireEvent.click(within(pane).getByRole("button", { name: "Retry" }));
  await vi.waitFor(() =>
    expect(within(pane).queryByRole("button", { name: "Retry" })).toBeNull(),
  );
});

test.each([
  { action: "Retry", edited: false },
  { action: "Retry", edited: true },
  { action: "Start Chat", edited: true },
])(
  "New Chat $action uses the intended creation request (edited: $edited)",
  async ({ action, edited }) => {
    const { ChatClientContext } = await import("@/features/chats/client");
    const { createMockChatClient } =
      await import("@/features/chats/mock-client");
    const client = createMockChatClient();
    const create = vi
      .spyOn(client, "createChat")
      .mockRejectedValueOnce(new Error("Synthetic refusal"));
    bridge.invoke.mockImplementation(bridgeDefault);
    render(
      <ChatClientContext value={client}>
        <App />
      </ChatClientContext>,
    );
    fireEvent.click(await screen.findByRole("button", { name: "Chats" }));
    const input = await screen.findByRole("textbox", {
      name: "Describe a task or ask a question",
    });
    fireEvent.change(input, { target: { value: "Keep these words" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await screen.findByRole("button", { name: "Retry" });
    expect(input).toHaveProperty("value", "Keep these words");
    if (edited) {
      fireEvent.change(input, { target: { value: "Edited words" } });
      fireEvent.click(
        await screen.findByRole("button", {
          name: "Claude Code, model Opus 5.5",
        }),
      );
      const effortSlider = screen.getByRole("slider", { name: "Effort" });
      for (
        let step = 0;
        step < 10 && effortSlider.getAttribute("aria-valuetext") !== "High";
        step += 1
      ) {
        fireEvent.keyDown(effortSlider, { key: "ArrowRight" });
      }
      expect(effortSlider.getAttribute("aria-valuetext")).toBe("High");
      fireEvent.keyDown(document.body, { key: "Escape" });
    }
    fireEvent.click(screen.getByRole("button", { name: action }));
    await vi.waitFor(() => expect(create).toHaveBeenCalledTimes(2));
    if (action === "Start Chat") {
      expect(create.mock.calls[1]?.[0].command_id).not.toBe(
        create.mock.calls[0]?.[0].command_id,
      );
      expect(create.mock.calls[1]?.[0].message).toBe("Edited words");
      expect(create.mock.calls[1]?.[0].effort).toBe("high");
    } else expect(create.mock.calls[1]?.[0]).toEqual(create.mock.calls[0]?.[0]);
    expect(client.created).toHaveLength(1);
  },
);

test("New Chat exposes its complete current pick before the first message", async () => {
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient } = await import("@/features/chats/mock-client");
  const client = createMockChatClient();
  bridge.invoke.mockImplementation(bridgeDefault);
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Chats" }));
  const trigger = await screen.findByRole("button", {
    name: "Claude Code, model Opus 5.5",
  });
  expect(client.created).toHaveLength(0);
  fireEvent.click(trigger);
  const tab = await screen.findByRole("tab", { name: "Claude Code" });
  expect(tab.getAttribute("aria-selected")).toBe("true");
  expect(
    within(tab).getByText("Claude Code").classList.contains("sr-only"),
  ).toBe(true);
  fireEvent.click(screen.getByRole("radio", { name: /^Sonnet 5/ }));
  const effortSlider = screen.getByRole("slider", { name: "Effort" });
  for (
    let step = 0;
    step < 10 && effortSlider.getAttribute("aria-valuetext") !== "High";
    step += 1
  ) {
    fireEvent.keyDown(effortSlider, { key: "ArrowRight" });
  }
  expect(effortSlider.getAttribute("aria-valuetext")).toBe("High");
  expect(
    screen.getByRole("button", {
      name: "Claude Code, model Sonnet 5, effort High",
    }),
  ).toBeTruthy();
  expect(client.created).toHaveLength(0);
});

test("Files folds search in its header and shares the Documents navigator keys and return focus", async () => {
  const user = userEvent.setup();
  const files = ["icon.png", "notes.txt"].map((name, index) => ({
    id: `library-${index}`,
    display_name: name,
    original_filename: name,
    size_bytes: index === 0 ? 567 : 17,
    kind: "local_snapshot",
    locator: `fixture/${name}`,
    added_at: "2026-11-14T10:46:00Z",
  }));
  mockFileViewReads(
    (
      command: string,
      args: { id?: string; ids?: string[]; query?: { search: string } } = {},
    ) => {
      if (command === "browse_attachments")
        return files.map((file) => attachmentBrowseFixture(file, "file"));
      if (command === "search_attachments")
        return files.map((attachment) => ({
          attachment,
          related: false,
          usage: {
            eligible: false,
            legacy_drafts_pending: false,
            protections: [],
          },
        }));
      if (command === "search_files") {
        const names = files
          .filter(({ display_name }) => display_name.includes("notes"))
          .map((file) => attachmentBrowseFixture(file, "text"));
        return { names, homes: [], names_count: names.length, work_count: 0 };
      }
      if (command === "attachment_availability")
        return files
          .filter(({ id }) => args.ids?.includes(id))
          .map(({ id }) => ({ id, state: "downloaded", progress: null }));
      if (command === "attachment_preview")
        return {
          attachment: files.find((file) => file.id === args.id),
          status: "unsupported",
          media_type: null,
          message: null,
          can_open: true,
          text_excerpt: { text: "Launch checklist", truncated: false },
          usage: { total: 1, legacy_drafts_pending: false, entries: [] },
        };
      if (command === "open_attachment") return null;
      return bridgeDefault(command, args);
    },
    bridge.invoke,
  );
  render(<App />);
  await openFiles();
  fireEvent.click(await screen.findByRole("radio", { name: "Recent" }));
  await screen.findByRole("button", { name: "icon.png" });
  const header = screen
    .getByRole("heading", { name: "Files" })
    .closest("header")!;
  fireEvent.click(within(header).getByRole("button", { name: "Search files" }));
  const search = within(header).getByRole("searchbox", {
    name: "Search files",
  });
  fireEvent.change(search, { target: { value: "notes" } });
  await waitFor(() =>
    expect(screen.queryByRole("button", { name: "icon.png" })).toBeNull(),
  );
  fireEvent.keyDown(search, { key: "Escape" });
  expect(within(header).queryByRole("searchbox")).toBeNull();
  const restored = await screen.findByRole("button", { name: "icon.png" });
  restored.focus();
  fireEvent.keyDown(restored, { key: "j" });
  const second = screen.getByRole("button", { name: "notes.txt" });
  expect(document.activeElement).toBe(second);
  expect(screen.queryByRole("region", { name: "notes.txt" })).toBeNull();
  fireEvent.keyDown(second, { key: "Enter" });
  const preview = await screen.findByRole("region", { name: "notes.txt" });
  await within(preview).findByText("Launch checklist");
  const openFile = within(preview).getByRole("button", { name: "Open file" });
  openFile.focus();
  fireEvent.click(openFile);
  await vi.waitFor(() =>
    expect(bridge.invoke).toHaveBeenCalledWith("open_attachment", {
      id: "library-1",
    }),
  );
  fireEvent.keyDown(openFile, { key: "Escape" });
  expect(screen.queryByRole("region", { name: "notes.txt" })).toBeNull();
  expect(document.activeElement).toBe(second);
  fireEvent.keyDown(second, { key: "Enter" });
  const reopened = await screen.findByRole("region", { name: "notes.txt" });
  fireEvent.keyDown(reopened, { key: "k", ctrlKey: true });
  const palette = await screen.findByRole("combobox", {
    name: "Search tickets and destinations",
  });
  fireEvent.change(palette, { target: { value: "attachments" } });
  expect(screen.getByRole("option", { name: /Back to Files/ })).toBeTruthy();
  fireEvent.keyDown(palette, { key: "Escape" });
  expect(palette).toHaveProperty("value", "");
  expect(document.activeElement).toBe(palette);
  fireEvent.keyDown(palette, { key: "Escape" });
  await vi.waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(
    within(reopened)
      .getByRole("button", { name: "More actions" })
      .getAttribute("aria-keyshortcuts"),
  ).toBe(".");
  fireEvent.keyDown(
    within(reopened).getByRole("heading", { name: "notes.txt" }),
    { key: "." },
  );
  const rename = await screen.findByRole("menuitem", { name: "Rename…" });
  rename.focus();
  await user.keyboard("{Enter}");
  const name = await within(reopened).findByRole("textbox", {
    name: "Display name",
  });
  expect(document.activeElement).toBe(name);
  fireEvent.keyDown(name, { key: "Escape" });
  expect(within(reopened).queryByRole("textbox")).toBeNull();
  expect(screen.getByRole("region", { name: "notes.txt" })).toBe(reopened);
  const more = within(reopened).getByRole("button", { name: "More actions" });
  expect(document.activeElement).toBe(more);
  fireEvent.keyDown(more, { key: "Escape" });
  expect(document.activeElement).toBe(second);
  expect(
    screen.queryByText(/Drop files anywhere on a ticket or Document/),
  ).toBeNull();
});

test.each(["missing", "quarantined", "unavailable"])(
  "Files keeps %s recovery and Used in navigation in the preview",
  async (state) => {
    let restored = false;
    let retry = false;
    const file = () => ({
      id: "attachment-state",
      display_name: "notes.txt",
      original_filename: "notes.txt",
      size_bytes: 17,
      kind: "local_snapshot",
      locator: "fixture/notes.txt",
      quarantined: state === "quarantined" && !restored,
    });
    const owner = bulkTicket(1, { title: "Attachment owner" });
    mockFileViewReads(
      (
        command: string,
        args: {
          id?: string;
          ids?: string[];
          reference?: string;
          quarantined?: boolean;
        } = {},
      ) => {
        if (command === "find_tickets") return [owner];
        if (command === "show_ticket") return owner;
        if (command === "attachment_browse_counts")
          return {
            ...(bridgeDefault(command) as object),
            quarantined: Number(file().quarantined),
          };
        if (command === "browse_attachments")
          return Boolean(args.quarantined) === file().quarantined
            ? [attachmentBrowseFixture(file(), "text")]
            : [];
        if (command === "attachment_availability")
          return args.ids?.includes(file().id)
            ? [{ id: file().id, state: "downloaded", progress: null }]
            : [];
        if (command === "attachment_preview")
          return {
            attachment: file(),
            status:
              state === "missing"
                ? "missing"
                : state === "unavailable" && !retry
                  ? "unavailable"
                  : "unsupported",
            media_type: null,
            message: null,
            can_open: state !== "missing",
            text_excerpt: retry
              ? { text: "Recovered preview", truncated: false }
              : null,
            usage: {
              total: 1,
              legacy_drafts_pending: false,
              entries: [
                {
                  kind: "ticket_attachment",
                  owner: "1",
                  label: "T-KQ1 · Attachment owner",
                  trashed: false,
                  target: { kind: "ticket", id: "T-KQ1" },
                },
              ],
            },
          };
        if (command === "restore_attachment") {
          restored = true;
          return file();
        }
        if (command === "quarantine_attachment") {
          restored = false;
          return file();
        }
        return bridgeDefault(command, args);
      },
      bridge.invoke,
    );
    render(<App />);
    await openFiles();
    if (state === "quarantined") {
      fireEvent.pointerDown(
        await screen.findByRole("button", { name: "More library actions" }),
        { button: 0, ctrlKey: false },
      );
      fireEvent.click(
        await screen.findByRole("menuitem", { name: /^Quarantine/ }),
      );
    } else {
      fireEvent.click(await screen.findByRole("radio", { name: "Recent" }));
    }
    fireEvent.click(await screen.findByRole("button", { name: "notes.txt" }));
    const pane = await screen.findByRole("region", { name: "notes.txt" });
    const stage = pane.querySelector(".attachment-preview-stage");
    if (state === "missing") {
      await within(pane).findByText("Missing from this computer");
      expect(
        within(pane).getByRole("button", { name: "Open file" }),
      ).toHaveProperty("disabled", true);
      expect(
        within(pane).getByRole("button", { name: "Restore from a backup…" }),
      ).toBeTruthy();
    } else if (state === "quarantined") {
      fireEvent.click(
        await within(pane).findByRole("button", { name: "Restore file" }),
      );
      await vi.waitFor(() =>
        expect(
          within(pane).queryByRole("button", { name: "Restore file" }),
        ).toBeNull(),
      );
      expect(bridge.invoke).toHaveBeenCalledWith(
        "restore_attachment",
        expect.objectContaining({ id: "attachment-state" }),
      );
      await screen.findByText("Restored notes.txt");
      fireEvent.click(screen.getByRole("button", { name: "Undo" }));
      await within(pane).findByRole("button", { name: "Restore file" });
      expect(bridge.invoke).toHaveBeenCalledWith(
        "quarantine_attachment",
        expect.objectContaining({ id: "attachment-state" }),
      );
    } else {
      await within(pane).findByText("Couldn’t read this file");
      retry = true;
      fireEvent.click(within(pane).getByRole("button", { name: "Retry" }));
      await within(pane).findByText("Recovered preview");
    }
    expect(pane.querySelector(".attachment-preview-stage")).toBe(stage);
    const details = within(pane).getByRole("button", { name: "Details" });
    if (details.getAttribute("aria-pressed") !== "true")
      fireEvent.click(details);
    const detailsPanel = await within(pane).findByRole("complementary", {
      name: "Details",
    });
    fireEvent.click(
      within(detailsPanel).getByRole("button", {
        name: "T-KQ1 · Attachment owner",
      }),
    );
    expect(
      await screen.findByRole("textbox", { name: "Title" }),
    ).toHaveProperty("value", "Attachment owner");
  },
);

test("a blocker removed and re-added through Linked is visible and can be removed with Undo", async () => {
  const current = bulkTicket(1, { title: "Waiting outcome" });
  const blocker = bulkTicket(2, { title: "Required outcome" });
  let linked = true;
  bridge.invoke.mockImplementation(
    (
      command: string,
      args?: { reference?: string; prerequisite?: string; dependent?: string },
    ) => {
      if (command === "find_tickets") return [current];
      if (command === "show_ticket")
        return args?.reference === blocker.reference ? blocker : current;
      if (command === "search_tickets") return [blocker];
      if (command === "add_dependency" || command === "remove_dependency") {
        linked = command === "add_dependency";
        return current;
      }
      if (command === "contextual_relationships") {
        const result = bridgeDefault(command) as {
          relationships: {
            prerequisites: { items: unknown[]; next_offset: null };
          };
        };
        result.relationships.prerequisites = {
          next_offset: null,
          items: linked
            ? [
                {
                  reference: blocker.reference,
                  title: { text: blocker.title },
                  status: "Todo",
                  trashed: false,
                  unresolved: true,
                },
              ]
            : [],
        };
        return result;
      }
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  fireEvent.click(
    await screen.findByRole("button", { name: /Waiting outcome/ }),
  );
  const removeLabel = `Remove ${blocker.reference} from Blocked by`;
  const remove = await screen.findByRole("button", { name: removeLabel });
  vi.useFakeTimers();
  fireEvent.click(remove);
  await act(async () => vi.advanceTimersByTimeAsync(401));
  vi.useRealTimers();
  await vi.waitFor(() =>
    expect(screen.queryByRole("button", { name: removeLabel })).toBeNull(),
  );
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "Add ticket property" }),
    { key: "ArrowDown" },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Blocked by…" }));
  const dialog = await screen.findByRole("dialog", { name: "Link a ticket" });
  fireEvent.change(
    within(dialog).getByRole("combobox", {
      name: "Ticket",
    }),
    { target: { value: blocker.reference } },
  );
  fireEvent.click(
    await screen.findByRole("option", { name: /Required outcome/ }),
  );
  fireEvent.click(within(dialog).getByRole("button", { name: "Link ticket" }));
  expect(await screen.findByRole("button", { name: removeLabel })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: removeLabel }));
  fireEvent.click(await screen.findByRole("button", { name: "Undo" }));
  expect(await screen.findByRole("button", { name: removeLabel })).toBeTruthy();
});

test("empty Ticket evidence adds, removes, and restores through Undo", async () => {
  const user = userEvent.setup();
  const current = bulkTicket(1, { title: "Evidence outcome" });
  let items: import("@/lib/api/client").Evidence[] = [];
  const writes = new Map<string, import("@/lib/api/client").Evidence>();
  const deletions = new Map<string, import("@/lib/api/client").Evidence>();
  let replyLost = false;
  let deleteFailed = false;
  bridge.invoke.mockImplementation(
    (
      command: string,
      args?: {
        input?: import("@/lib/api/client").EvidenceInput;
        requestId?: string;
        id?: string;
        deletionRequestId?: string;
      },
    ) => {
      if (command === "find_tickets") return [current];
      if (command === "show_ticket") return current;
      if (command === "ticket_evidence_page")
        return { items, total: items.length };
      if (command === "add_evidence") {
        const key = args?.requestId ?? "";
        const known = writes.get(key);
        if (known) return known;
        const item: import("@/lib/api/client").Evidence = {
          id: crypto.randomUUID(),
          kind: "pull_request",
          name: "Review",
          value: "example/app#42",
          editing_agent: null,
          created_at: "2026-11-16T00:00:00Z",
          updated_at: "2026-11-16T00:00:00Z",
          ...args?.input,
        };
        writes.set(key, item);
        items = [...items, item];
        return item;
      }
      if (command === "delete_evidence") {
        if (!deleteFailed) {
          deleteFailed = true;
          throw new Error("SYNTHETIC_DELETE_FAILURE");
        }
        if (!args?.requestId) throw new Error("Missing deletion request ID");
        if (deletions.has(args.requestId)) return;
        const item = items.find(({ id }) => id === args?.id);
        if (!item) throw new Error("Missing evidence to delete");
        deletions.set(args.requestId, item);
        items = items.filter(({ id }) => id !== item.id);
        return;
      }
      if (command === "undo_evidence_removal") {
        const item = deletions.get(args?.deletionRequestId ?? "");
        if (!item) throw new Error("Unknown deletion request");
        if (!items.some(({ id }) => id === item.id)) items = [...items, item];
        if (!replyLost) {
          replyLost = true;
          throw {
            code: "failed",
            message: "The restoration reply was lost. Try again.",
          };
        }
        return;
      }
      return bridgeDefault(command);
    },
  );
  render(<App />);
  fireEvent.click(
    await screen.findByRole("button", { name: /Evidence outcome/ }),
  );
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "Add ticket property" }),
    { key: "Enter" },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Evidence…" }));
  const dialog = await screen.findByRole("dialog", { name: "Add evidence" });
  fireEvent.change(within(dialog).getByLabelText("Name"), {
    target: { value: "Review" },
  });
  fireEvent.change(within(dialog).getByLabelText("Pull request URL"), {
    target: { value: "example/app#42" },
  });
  fireEvent.click(within(dialog).getByRole("button", { name: "Add evidence" }));
  const actions = await screen.findByRole("button", {
    name: "Actions for Review",
  });
  await vi.waitFor(() =>
    expect(screen.queryByRole("dialog", { name: "Add evidence" })).toBeNull(),
  );
  await vi.waitFor(() => expect(actions.hasAttribute("disabled")).toBe(false));
  expect(actions.isConnected).toBe(true);
  const addedId = items[0]?.id;
  expect(addedId).toBeTruthy();
  screen.getByRole("button", { name: "Actions for Review" }).focus();
  await user.keyboard("{Enter}");
  await user.click(
    await screen.findByRole("menuitem", { name: "Delete" }, { timeout: 1500 }),
  );
  const failure = await screen.findByRole("alert");
  expect(failure.textContent).toContain("Couldn't delete the evidence");
  expect(
    screen.getByRole("button", { name: "Actions for Review" }),
  ).toBeTruthy();
  await user.click(within(failure).getByRole("button", { name: "Retry" }));
  await waitFor(() =>
    expect(
      screen.queryByRole("button", { name: "Actions for Review" }),
    ).toBeNull(),
  );
  await user.click(await screen.findByRole("button", { name: "Undo" }));
  await user.click(await screen.findByRole("button", { name: "Retry" }));
  await screen.findByRole("button", { name: "Actions for Review" });
  expect(
    screen.getAllByRole("button", { name: "Actions for Review" }),
  ).toHaveLength(1);
  expect(items.map(({ id }) => id)).toEqual([addedId]);
  const undoRequests = bridge.invoke.mock.calls.filter(
    ([command]) => command === "undo_evidence_removal",
  );
  expect(undoRequests).toHaveLength(2);
  expect(undoRequests[0]).toEqual(undoRequests[1]);
  // A keyboard selection reaches the same immediate removal and Undo.
  screen.getByRole("button", { name: "Actions for Review" }).focus();
  await user.keyboard("{Enter}");
  await user.keyboard("{End}{Enter}");
  await waitFor(() =>
    expect(
      screen.queryByRole("button", { name: "Actions for Review" }),
    ).toBeNull(),
  );
  await user.click(await screen.findByRole("button", { name: "Undo" }));
  expect(
    await screen.findByRole("button", { name: "Actions for Review" }),
  ).toBeTruthy();
  expect(items.map(({ id }) => id)).toEqual([addedId]);
});

test("empty Ticket Files adds an existing file and detaches with Undo", async () => {
  const current = bulkTicket(1, { title: "File outcome" });
  const file = {
    id: "file-one",
    display_name: "review.txt",
    original_filename: "review.txt",
    size_bytes: 12,
    kind: "local_snapshot",
    locator: "review.txt",
  };
  let attached = false;
  bridge.invoke.mockImplementation(
    (command: string, args?: { present?: boolean }) => {
      if (command === "find_tickets") return [current];
      if (command === "show_ticket") return current;
      if (command === "ticket_attachments") return attached ? [file] : [];
      if (command === "search_attachments")
        return [
          {
            attachment: file,
            related: false,
            usage: {
              eligible: true,
              legacy_drafts_pending: false,
              protections: [],
            },
          },
        ];
      if (command === "inspect_attachment") return file;
      if (command === "set_ticket_attachment") {
        attached = Boolean(args?.present);
        return;
      }
      if (command === "attachment_preview")
        return {
          attachment: file,
          status: "unsupported",
          media_type: null,
          message: null,
          can_open: true,
          usage: {
            total: attached ? 1 : 0,
            legacy_drafts_pending: false,
            entries: [],
          },
        };
      return bridgeDefault(command);
    },
  );
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /File outcome/ }));
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "Add ticket property" }),
    {
      key: "Enter",
    },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "File…" }));
  fireEvent.click(await screen.findByRole("radio", { name: "Existing files" }));
  fireEvent.click(
    await screen.findByRole("checkbox", { name: "Select review.txt" }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Insert selected" }));
  fireEvent.contextMenu(
    await screen.findByRole("button", { name: "review.txt" }),
  );
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Detach from ticket" }),
  );
  fireEvent.click(await screen.findByRole("button", { name: "Undo" }));
  expect(
    await screen.findByRole("button", { name: "review.txt" }),
  ).toBeTruthy();
});

test("Linked shows a blocking subticket once and the scrolled title reuses its header", async () => {
  const current = bulkTicket(1, { title: "A long outcome to keep in view" });
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "find_tickets") return [current];
    if (command === "show_ticket") return current;
    if (command === "contextual_relationships") {
      const item = {
        reference: "T-KQ2",
        title: { text: "The shared prerequisite" },
        status: "Todo",
        trashed: false,
        unresolved: true,
      };
      return {
        relationships: {
          parent: null,
          children: { items: [item], next_offset: null },
          children_progress: { total: 1, done: 0 },
          prerequisites: { items: [item], next_offset: null },
          blocking: { items: [], next_offset: null },
          related: { items: [], next_offset: null },
          discovered_while: { items: [], next_offset: null },
          discoveries: { items: [], next_offset: null },
          duplicate_of: null,
          duplicates: { items: [], next_offset: null },
        },
      };
    }
    return bridgeDefault(command);
  });
  render(<App />);
  fireEvent.click(
    await screen.findByRole("button", { name: /A long outcome/ }),
  );
  expect(await screen.findByRole("heading", { name: "Linked" })).toBeTruthy();
  expect(
    screen.getAllByRole("button", { name: "The shared prerequisite" }),
  ).toHaveLength(1);
  expect(screen.getByText("Todo · blocks this")).toBeTruthy();
  fireEvent.keyDown(
    screen.getByRole("button", { name: "Actions for linked T-KQ2" }),
    { key: "Enter" },
  );
  expect(
    await screen.findByRole("menuitem", { name: "Remove subticket" }),
  ).toBeTruthy();
  expect(screen.getByRole("menuitem", { name: "Remove blocker" })).toBeTruthy();
  fireEvent.keyDown(screen.getByRole("menuitem", { name: "Remove blocker" }), {
    key: "Escape",
  });
  const reference = screen.getByRole("heading", { name: current.reference });
  const header = reference.closest("header");
  if (!header) throw new Error("Ticket header is missing");
  const scroller = document.querySelector(".detail-scroll");
  if (!scroller) throw new Error("Ticket scroller is missing");
  const title = document.querySelector<HTMLElement>(
    ".detail-content:not([hidden]) .editor-title",
  );
  if (!title) throw new Error("Ticket title is missing");
  const box = title.getBoundingClientRect();
  vi.spyOn(title, "getBoundingClientRect").mockImplementation(() => ({
    ...box,
    bottom: 100 - scroller.scrollTop,
  }));
  fireEvent.scroll(scroller, { target: { scrollTop: 300 } });
  expect(
    within(header).getByText(/A long outcome to keep in view/).textContent,
  ).toBe(current.title);
  expect(reference.closest("header")).toBe(header);
  fireEvent.scroll(scroller, { target: { scrollTop: 0 } });
  expect(
    within(header).queryByText(/A long outcome to keep in view/),
  ).toBeNull();
});

test("an empty Ticket shows its empty Activity and R opens its composer without losing its draft", async () => {
  const current = bulkTicket(99, { title: "Quiet outcome" });
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "find_tickets") return [current];
    if (command === "show_ticket") return current;
    return bridgeDefault(command);
  });
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /Quiet outcome/ }));
  await screen.findByRole("button", { name: "Add ticket property" });
  expect(
    await screen.findByText("No updates or recorded changes yet."),
  ).toBeTruthy();
  expect(
    screen.getAllByRole("group", { name: "Ticket properties" }),
  ).toHaveLength(1);
  fireEvent.keyDown(document.body, { key: "r" });
  expect(await screen.findByRole("heading", { name: "Activity" })).toBeTruthy();
  fireEvent.click(
    await screen.findByRole("button", { name: "Edit Markdown source" }),
  );
  const brief = await screen.findByRole("textbox", {
    name: "New update source",
  });
  fireEvent.change(brief, { target: { value: "A retained update draft" } });
  fireEvent.keyDown(brief, { key: "Escape" });
  expect(
    screen.getByRole("textbox", { name: "New update source" }),
  ).toHaveProperty("value", "A retained update draft");
});

test.each([
  ["wide", "resolves", "while Settings is open"],
  ["compact", "resolves", "after returning to Inbox"],
  ["compact", "rejects", "after returning to Inbox"],
])(
  "returning from Source Control in %s Settings preserves Inbox Evidence when a pending walk %s %s",
  async (layout, outcome, timing) => {
    viewportState.narrowViewport = layout === "compact";
    const ticket = bulkTicket(1, { title: "Review the integration" });
    const nextTicket = bulkTicket(2, { title: "Review the next update" });
    const timestamp = "2026-11-15T00:00:00Z";
    const entry = {
      id: 201,
      reference: ticket.reference,
      title: ticket.title,
      kind: "status",
      from_value: "In progress",
      to_value: "In review",
      timestamp,
      editing_agent: "codex",
      read: true,
    };
    const entries = [
      entry,
      {
        ...entry,
        id: 202,
        reference: nextTicket.reference,
        title: nextTicket.title,
        timestamp: "2026-11-14T00:00:00Z",
      },
    ];
    const key = { repository: "acme/app", number: 31 };
    const item = {
      id: "linked-pr",
      kind: "pull_request",
      name: "Integration pull request",
      value: "https://github.com/acme/app/pull/31",
      editing_agent: null,
      created_at: timestamp,
      updated_at: timestamp,
    };
    let signedIn = false;
    let refreshed = false;
    let deferWalkRead = false;
    let finishWalkRead: (() => void) | undefined;
    bridge.invoke.mockImplementation(async (command, args) => {
      if (command === "find_tickets") return [ticket, nextTicket];
      if (command === "show_ticket")
        return args.reference === nextTicket.reference ? nextTicket : ticket;
      if (command === "inbox_attention") {
        if (deferWalkRead) {
          deferWalkRead = false;
          await new Promise<void>((resolve, reject) => {
            finishWalkRead =
              outcome === "resolves"
                ? resolve
                : () => reject(new Error("Inbox read failed"));
          });
        }
        return {
          entries,
          reviews: [ticket, nextTicket].map((item) => ({
            reference: item.reference,
            status: item.status,
            latest_status_change: null,
          })),
          reminders: [],
        };
      }
      if (command === "get_github_repositories") {
        const integration = githubIntegration(
          signedIn ? "connected" : "not_signed_in",
        );
        return {
          id: integration.id,
          repositories: integration.repositories,
          project_sites_without_rules: integration.project_sites_without_rules,
          has_tracked_tickets: integration.has_tracked_tickets,
        };
      }
      if (command === "get_github_readiness") {
        const integration = githubIntegration(
          signedIn ? "connected" : "not_signed_in",
        );
        return {
          hosts: integration.hosts,
          migration_notices: integration.migration_notices,
        };
      }
      if (command === "get_github_host_readiness")
        return githubIntegration(signedIn ? "connected" : "not_signed_in")
          .hosts[0];
      if (command === "set_foreground_pull_request_ticket") return;
      if (command === "ticket_evidence_page")
        return {
          items: [],
          total: 1,
          ordinary_total: 0,
          pull_requests: [{ key, evidence: [item] }],
        };
      if (command === "ticket_pull_requests") {
        if (
          signedIn &&
          args.reference === ticket.reference &&
          args.mode === "refresh"
        )
          refreshed = true;
        return [
          {
            key,
            login: refreshed ? "octo" : null,
            problem: refreshed ? null : { kind: "github_sign_in" },
            observation: refreshed
              ? {
                  title: "Verified integration",
                  state: "open",
                  last_checked_at: timestamp,
                  ended_at: null,
                }
              : null,
          },
        ];
      }
      return bridgeDefault(command, args);
    });
    const user = userEvent.setup();
    render(<App />);
    if (viewportState.narrowViewport)
      await user.click(
        await screen.findByRole("button", { name: "Open navigation" }),
      );
    await user.click(await screen.findByRole("button", { name: /^Inbox/ }));
    const entryAction = { name: /T-KQ1.*Review the integration/ };
    await user.click(await screen.findByRole("button", entryAction));
    expect(screen.getByRole("region", { name: "Inbox triage" })).toBeTruthy();
    expect(screen.getByText("1 of 2")).toBeTruthy();
    const sourceControl = await screen.findByRole("button", {
      name: "Open Source Control",
    });
    deferWalkRead = true;
    fireEvent.keyDown(screen.getByRole("button", entryAction), { key: "j" });
    expect(finishWalkRead).toBeTypeOf("function");
    await user.click(sourceControl);
    await screen.findByRole("heading", { level: 1, name: "Source Control" });
    expect(screen.queryByRole("region", { name: "Inbox triage" })).toBeNull();
    if (timing === "while Settings is open")
      await act(async () => finishWalkRead?.());
    // A login made while in Settings becomes visible to Evidence on recheck.
    signedIn = true;
    if (viewportState.narrowViewport)
      await user.click(
        screen.getByRole("button", {
          name: /Source Control, Settings sections/,
        }),
      );
    await user.click(screen.getByRole("button", { name: "Back to Inbox" }));
    if (timing === "after returning to Inbox")
      await act(async () => finishWalkRead?.());

    expect(screen.getByRole("region", { name: "Inbox triage" })).toBeTruthy();
    expect(
      screen.queryByText("Couldn't load the next Inbox entry."),
    ).toBeNull();
    expect(screen.queryByText("Couldn't load the Inbox.")).toBeNull();
    expect(screen.getByText("1 of 2")).toBeTruthy();
    expect(
      screen.getByRole("button", entryAction).closest('[aria-current="true"]'),
    ).toBeTruthy();
    const evidence = screen.getByRole("heading", {
      level: 2,
      name: /^Evidence/,
    });
    await waitFor(() => expect(document.activeElement).toBe(evidence));
    expect(
      await screen.findByRole("button", {
        name: "View changes for Verified integration",
      }),
    ).toBeTruthy();
    await user.keyboard("j");
    expect(await screen.findByText("2 of 2")).toBeTruthy();
  },
);

test("Inbox shows one preview for an update that is also the ticket's latest report", async () => {
  const ticket = bulkTicket(1, { status: "In progress" });
  const timestamp = "2026-11-15T00:00:00Z";
  const brief = "The checkout receipt matches the charge.";
  const update = {
    id: "receipt",
    ticket_id: ticket.id,
    brief,
    reported_at: timestamp,
    updated_at: timestamp,
    editing_agent: "codex",
    supporting_document_id: null,
  };
  await renderBulk({
    find_tickets: () => [ticket],
    show_ticket: () => ticket,
    latest_update: () => ({
      ...update,
      activity_id: update.id,
      brief: { text: brief, truncated: false },
    }),
    get_activity: () => update,
    activity_update_count: () => 1,
    activity_feed: () => [{ type: "authored", activity: update }],
    inbox_attention: () => ({
      entries: [
        {
          id: 11,
          reference: ticket.reference,
          title: ticket.title,
          kind: "activity",
          from_value: update.id,
          to_value: brief,
          timestamp,
          editing_agent: "codex",
          read: true,
        },
      ],
      reviews: [],
      reminders: [],
    }),
  });
  const flush = () =>
    act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
  fireEvent.click(screen.getByRole("button", { name: /^Inbox/ }));
  await flush();
  fireEvent.click(screen.getByRole("button", { name: /T-KQ1.*First/ }));
  await flush();
  expect(screen.queryByRole("region", { name: "Latest update" })).toBeNull();
  expect(
    within(screen.getByRole("region", { name: "Inbox triage" })).getByText(
      brief,
    ),
  ).toBeTruthy();
  expect(
    within(screen.getByRole("region", { name: "Activity" })).getByText(brief),
  ).toBeTruthy();
});

test("Inbox can send back the original review, cancel without a decision, and retry the same reason", async () => {
  let ticket = {
    ...bulkTicket(1, { status: "In review" }),
    status_history_number: 12,
  };
  const timestamp = "2026-11-15T00:00:00Z";
  const entry = {
    id: 201,
    reference: ticket.reference,
    title: ticket.title,
    kind: "status",
    from_value: "In progress",
    to_value: "In review",
    timestamp,
    editing_agent: "codex",
    read: true,
  };
  const report = {
    activity_id: "original-review",
    brief: { text: "Verified the original payment report.", truncated: false },
    reported_at: timestamp,
    updated_at: timestamp,
    editing_agent: "codex",
    supporting_document_id: null,
  };
  const reason = "Please verify the receipt on the second retry.";
  const sendBack = vi
    .fn()
    .mockRejectedValueOnce({ code: "failed", message: "Disconnected" })
    .mockImplementationOnce(() => {
      ticket = { ...ticket, status: "In progress", status_history_number: 13 };
      return ticket;
    });
  await renderBulk({
    find_tickets: () => [ticket],
    show_ticket: () => ticket,
    latest_review_report: () => report,
    latest_update: () => ({
      ...report,
      activity_id: "later",
      brief: { text: "Later update", truncated: false },
    }),
    inbox_attention: () => ({
      entries: [entry],
      reviews: [
        {
          reference: ticket.reference,
          status: ticket.status,
          status_history_number: ticket.status_history_number,
          latest_status_change: entry,
          current_review_entry_id: entry.id,
        },
      ],
      reminders: [],
    }),
    send_back_destination: () => "In progress",
    send_back: sendBack,
  });
  const flush = () =>
    act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
  fireEvent.click(screen.getByRole("button", { name: /^Inbox/ }));
  await flush();
  fireEvent.click(screen.getByRole("button", { name: /waiting for you/ }));
  await flush();
  const card = within(screen.getByRole("region", { name: "Inbox triage" }));
  const open = () =>
    fireEvent.click(card.getByRole("button", { name: "Ask for a change" }));
  expect(card.getByText(report.brief.text)).toBeTruthy();
  open();
  const field = card.getByRole("textbox", { name: "What needs to change?" });
  expect(document.activeElement).toBe(field);
  fireEvent.click(card.getByRole("button", { name: "Cancel" }));
  expect(sendBack).not.toHaveBeenCalled();
  expect(document.activeElement).toBe(
    card.getByRole("button", { name: "Ask for a change" }),
  );
  open();
  fireEvent.change(
    card.getByRole("textbox", { name: "What needs to change?" }),
    { target: { value: reason } },
  );
  await flush();
  expect(card.getByText("Moves the ticket to In progress")).toBeTruthy();
  fireEvent.click(
    card.getByRole("button", { name: "Ask for a change · In progress" }),
  );
  await flush();
  expect(
    card.getByRole("textbox", { name: "What needs to change?" }),
  ).toHaveProperty("value", reason);
  const failure = screen.getByText(/Couldn't ask for a change on T-KQ1/);
  fireEvent.click(
    within(failure.closest('[role="alert"]') as HTMLElement).getByRole(
      "button",
      { name: "Retry" },
    ),
  );
  await flush();
  expect(card.getByText(reason)).toBeTruthy();
  expect(sendBack).toHaveBeenCalledTimes(2);
  expect(sendBack.mock.calls[1]).toEqual(sendBack.mock.calls[0]);
  expect(ticket.status).toBe("In progress");
});

test("Inbox triage accepts review with Undo, keeps the reading queue still, and uses the folded Activity composer", async () => {
  await import("@/features/markdown/MarkdownEditor");
  let first = {
    ...bulkTicket(1, { status: "In review" }),
    status_history_number: 12,
  };
  const second = bulkTicket(2);
  let due: string | null = "2020-01-01T00:00:00Z";
  const timestamp = "2026-11-15T00:00:00Z";
  let entries = [
    {
      id: 201,
      reference: "T-KQ1",
      title: "First",
      kind: "status",
      from_value: "In progress",
      to_value: "In review",
      timestamp,
      editing_agent: "codex",
      read: false,
    },
    {
      id: 202,
      reference: "T-KQ2",
      title: "Second",
      kind: "reminder",
      from_value: "",
      to_value: due,
      timestamp,
      editing_agent: null,
      read: false,
    },
  ];
  await renderBulk({
    attachment_workspace_id: () => "triage-test",
    latest_update: () => null,
    is_following: () => false,
    find_tickets: () => [first, second],
    show_ticket: ({ reference }: { reference: string }) =>
      reference === "T-KQ1" ? first : second,
    ticket_history: ({ reference }: { reference: string }) =>
      reference === "T-KQ1"
        ? [
            {
              kind: "status",
              from_value: "In progress",
              to_value: first.status,
              timestamp,
              editing_agent: "codex",
            },
          ]
        : [],
    reminder: ({ reference }: { reference: string }) =>
      reference === "T-KQ2" ? due : null,
    inbox_attention: () => ({
      entries,
      reviews: [
        {
          reference: "T-KQ1",
          status: first.status,
          status_history_number: first.status_history_number,
          current_review_entry_id: first.status === "In review" ? 201 : null,
          latest_status_change: {
            kind: "status",
            from_value: "In progress",
            to_value: first.status,
            timestamp,
            editing_agent: "codex",
          },
        },
      ],
      reminders: due ? [{ reference: "T-KQ2", due_at: due }] : [],
    }),
    set_inbox_read: ({ ids, read }: { ids: number[]; read: boolean }) => {
      entries = entries.map((entry) =>
        ids.includes(entry.id) ? { ...entry, read } : entry,
      );
    },
    change_ticket: ({ patch }: { patch: { status: string } }) => {
      first = { ...first, status: patch.status };
      return first;
    },
    set_reminder: ({ dueAt }: { dueAt: string | null }) => {
      due = dueAt;
    },
  });
  fireEvent.click(screen.getByRole("button", { name: /^Inbox/ }));
  const flush = () =>
    act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
  await flush();
  const review = screen.getByRole("button", {
    name: /T-KQ1.*First.*waiting for you/,
  });
  review.focus();
  fireEvent.keyDown(review, { key: "j" });
  await flush();
  const card = screen.getByRole("region", { name: "Inbox triage" });
  expect(
    within(card).getByRole("button", { name: /Move to Done/ }),
  ).toBeTruthy();
  expect(screen.getByText("1 of 2")).toBeTruthy();
  const order = () =>
    [...document.querySelectorAll(".inbox-title")].map(
      (row) => row.textContent,
    );
  const before = order();
  fireEvent.keyDown(review, { key: "Enter", ctrlKey: true });
  await flush();
  expect(first.status).toBe("Done");
  expect(order()).toEqual(before);
  expect(review.textContent).toContain("Review resolved · Done");
  expect(review.closest("section")?.querySelector("h2")?.textContent).toContain(
    "Needs you",
  );
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await flush();
  expect(first.status).toBe("In review");
  fireEvent.click(review);
  await flush();
  fireEvent.keyDown(review, { key: "e" });
  await flush();
  expect(entries[0]?.read).toBe(false);
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await flush();
  expect(entries[0]?.read).toBe(true);
  const reminder = screen.getByRole("button", {
    name: /T-KQ2.*Second.*Unread.*Your reminder is due/,
  });
  reminder.focus();
  expect(document.activeElement).toBe(reminder);
  fireEvent.keyDown(reminder, { key: "e" });
  await flush();
  expect(entries.map((entry) => entry.read)).toEqual([true, true]);
  const cardRead = within(card).getByRole("button", { name: "Mark unread" });
  cardRead.focus();
  fireEvent.keyDown(cardRead, { key: "e" });
  await flush();
  expect(entries.map((entry) => entry.read)).toEqual([false, true]);
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await flush();
  expect(entries.map((entry) => entry.read)).toEqual([true, true]);
  fireEvent.keyDown(review, { key: "r" });
  await flush();
  const update = screen.getByRole("textbox", { name: "New update rich text" });
  expect(update.textContent || (update as HTMLTextAreaElement).value).toContain(
    "Re:",
  );
  expect(update.textContent || (update as HTMLTextAreaElement).value).toContain(
    "codex",
  );
  fireEvent.keyDown(update, { key: "h" });
  expect(screen.queryByRole("menu")).toBeNull();
  review.focus();
  fireEvent.keyDown(review, { key: "j" });
  await flush();
  expect(screen.getByText("2 of 2")).toBeTruthy();
  expect(document.activeElement).toBe(reminder);
  fireEvent.keyDown(review, { key: "h" });
  await flush();
  fireEvent.click(screen.getByRole("menuitem", { name: /In 1 hour/ }));
  await flush();
  expect(due).not.toBe("2020-01-01T00:00:00Z");
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await flush();
  expect(due).toBe("2020-01-01T00:00:00Z");
});

test.for([
  ["1", "title"],
  ["2", "title"],
  ["3", "title"],
  ["1", "choice"],
  ["1", "retry"],
  ["1", "multiple"],
  ["1", "move during exit"],
  ["1", "typing"],
] as const)(
  "Inbox approval %s from %s keeps keyboard triage through the next review",
  async ([choice, mode], { onTestFinished }) => {
    const user = userEvent.setup();
    const multiple = mode === "multiple" || mode === "move during exit";
    const { ChatClientContext } = await import("@/features/chats/client");
    const { createMockChatClient, chatState } =
      await import("@/features/chats/mock-client");
    let ticket = {
      ...bulkTicket(1, { status: "In review" }),
      status_history_number: 12,
    };
    const review = {
      id: 301,
      reference: "T-KQ1",
      title: "First",
      kind: "status",
      from_value: "In progress",
      to_value: "In review",
      timestamp: "2026-11-16T00:00:00Z",
      editing_agent: "codex",
      read: true,
    };
    const chats = createMockChatClient({
      chats: [
        {
          chat: chatState({
            id: "triage-chat",
            title: "Triage Chat",
            activity: "idle",
            links: [
              {
                kind: "ticket",
                id: "1",
                reference: "T-KQ1",
                title: "First",
                status: "Todo",
              },
            ],
          }),
        },
      ],
    });
    bridge.invoke.mockImplementation(
      (
        command: string,
        args?: { reference?: string; patch?: { status?: string } },
      ) => {
        if (command === "find_tickets") return [ticket];
        if (command === "show_ticket") return ticket;
        if (command === "change_ticket") {
          ticket = { ...ticket, status: args?.patch?.status ?? ticket.status };
          return ticket;
        }
        if (command === "ticket_history") return [review];
        if (command === "inbox_attention")
          return {
            entries: [review],
            reviews: [
              {
                reference: "T-KQ1",
                status: ticket.status,
                status_history_number: ticket.status_history_number,
                latest_status_change: review,
                current_review_entry_id: review.id,
              },
            ],
            reminders: [],
          };
        return bridgeDefault(command, args);
      },
    );
    const app = (
      <ChatClientContext value={chats}>
        <App />
      </ChatClientContext>
    );
    render(multiple ? <MotionProvider>{app}</MotionProvider> : app);
    act(() =>
      chats.push("triage-chat", {
        kind: "request",
        id: "triage-request",
        at: "2026-11-16T00:00:00Z",
        request: "approval",
        title: "wants to run",
        command: "npm test -- board",
        options: [
          { id: "allow", label: "Allow once", approval_scope: "allow_once" },
          {
            id: "session",
            label: "Allow for this session",
            approval_scope: "allow_for_session",
          },
          { id: "deny", label: "Decline", approval_scope: "deny_once" },
        ],
        state: "pending",
        free_text: false,
      }),
    );
    fireEvent.click(await screen.findByRole("button", { name: /^Inbox/ }));
    const approval = await screen.findByRole("button", {
      name: /^Triage Chat/,
    });
    const queue = document.querySelector(".inbox");
    if (multiple) onTestFinished(applyTokens({ "--dur-exit": `${EXIT_MS}ms` }));
    approval.focus();
    // A Chat entry opens its Chat at the decision, with no triage card first.
    await user.keyboard("{Enter}");
    const heading = await screen.findByRole("heading", { name: "Triage Chat" });
    expect(heading.closest("#detail")).toBeTruthy();
    expect(screen.queryByRole("region", { name: "Inbox triage" })).toBeNull();
    expect(document.querySelector(".inbox")).toBe(queue);
    expect(screen.getByRole("heading", { name: "Inbox" })).toBeTruthy();
    const answerChat = chats.answer.bind(chats);
    const answer = vi.spyOn(chats, "answer");
    const requestTitle = await screen.findByRole("heading", {
      name: "wants to run",
    });
    expect(document.activeElement).toBe(requestTitle);
    const request = screen.getByRole("group", { name: "wants to run" });
    const controls = within(request);
    expect(
      controls
        .getByRole("button", { name: "Allow once" })
        .getAttribute("aria-keyshortcuts"),
    ).toBe("1");
    expect(
      controls
        .getByRole("button", { name: "Decline" })
        .getAttribute("aria-keyshortcuts"),
    ).toBe("3");
    expect(
      controls.getByRole("button", { name: "More ways to allow" }),
    ).toHaveProperty("ariaExpanded", "false");
    if (multiple)
      act(() =>
        chats.push("triage-chat", {
          kind: "request",
          id: "second-request",
          at: "2026-11-16T00:00:01Z",
          request: "approval",
          title: "wants another command",
          command: "npm run build",
          options: [{ id: "build", label: "Allow build" }],
          state: "pending",
          free_text: false,
        }),
      );
    if (mode === "retry")
      answer.mockRejectedValueOnce(new Error("Disconnected"));
    let releaseAnswer = () => {};
    if (mode === "typing") {
      const waiting = new Promise<void>((resolve) => {
        releaseAnswer = resolve;
      });
      answer.mockImplementationOnce(async (...args) => {
        await waiting;
        await answerChat(...args);
      });
    }
    const exit = multiple ? freezeMotionClock() : null;
    if (exit) {
      onTestFinished(exit.restore);
      await exit.restInput();
    }
    if (mode === "choice")
      await user.click(screen.getByRole("button", { name: "Allow once" }));
    else await user.keyboard(choice);
    if (mode === "retry") {
      expect(await screen.findByText(/Pick again to retry/)).toBeTruthy();
      expect(document.activeElement).toBe(requestTitle);
      const failure = screen.getByRole("alert");
      expect(within(failure).getByText("Answer not sent")).toBeTruthy();
      expect(
        within(screen.getByRole("region", { name: "Triage Chat" })).getByText(
          "npm test -- board",
        ),
      ).toBeTruthy();
      const details = within(failure).getByRole("button", { name: "Details" });
      await user.click(details);
      const popup = await screen.findByRole("dialog", {
        name: "Failure details",
      });
      expect(within(popup).getByText(/Disconnected/)).toBeTruthy();
      await user.keyboard("{Escape}");
      expect(
        screen.queryByRole("dialog", { name: "Failure details" }),
      ).toBeNull();
      expect(document.activeElement).toBe(details);
      act(() => requestTitle.focus());
      expect(
        approval.closest(".inbox-entry")?.getAttribute("aria-current"),
      ).toBe("true");
      expect(screen.getByRole("heading", { name: "Triage Chat" })).toBeTruthy();
      expect((await chats.openChat("triage-chat")).items).toContainEqual(
        expect.objectContaining({ id: "triage-request", state: "pending" }),
      );
      await user.keyboard(choice);
    }
    if (mode === "typing") {
      const composer = screen.getByRole("textbox", { name: /Codex/ });
      act(() => composer.focus());
      await user.keyboard("1j");
      act(() => releaseAnswer());
      expect(answer.mock.calls).toEqual([
        ["triage-chat", "triage-request", { option_id: "allow" }],
      ]);
      await vi.waitFor(() =>
        expect(
          screen.queryByRole("group", { name: "wants to run" }),
        ).toBeNull(),
      );
      expect(document.activeElement).toBe(composer);
      expect(composer).toHaveProperty("value", "1j");
      act(() =>
        chats.push("triage-chat", {
          kind: "response",
          id: "external-update",
          at: "2026-11-16T00:01:00Z",
          text: "Host update",
          state: "complete",
        }),
      );
      expect(await screen.findByText("Host update")).toBeTruthy();
      expect(document.activeElement).toBe(composer);
      expect(composer).toHaveProperty("value", "1j");
      expect(document.querySelector(".inbox")).toBe(queue);
      return;
    }
    if (exit) {
      await exit.advance(10);
      expect(requestTitle.isConnected).toBe(true);
      expect(
        requestTitle.closest("[data-request]")?.hasAttribute("inert"),
      ).toBe(true);
      expect(
        screen.queryByRole("heading", { name: "wants another command" }),
      ).toBeNull();
      const composer = screen.getByRole("textbox", { name: /Codex/ });
      if (mode === "move during exit") act(() => composer.focus());
      await exit.advance(SETTLED_MS);
      exit.restore();
      const nextRequest = await screen.findByRole("heading", {
        name: "wants another command",
      });
      if (mode === "move during exit") {
        expect(document.activeElement).toBe(composer);
        expect(answer).toHaveBeenCalledTimes(1);
        return;
      }
      await vi.waitFor(() => expect(document.activeElement).toBe(nextRequest));
      expect(screen.getByRole("heading", { name: "Triage Chat" })).toBeTruthy();
      await user.keyboard("1");
      await vi.waitFor(() =>
        expect(answer).toHaveBeenCalledWith("triage-chat", "second-request", {
          option_id: "build",
        }),
      );
    }
    const option =
      choice === "1"
        ? { id: "allow", label: "Allow once", approval_scope: "allow_once" }
        : choice === "2"
          ? {
              id: "session",
              label: "Allow for this session",
              approval_scope: "allow_for_session",
            }
          : { id: "deny", label: "Decline" };
    const decision = [
      "triage-chat",
      "triage-request",
      { option_id: option.id },
    ];
    await vi.waitFor(() =>
      expect(answer.mock.calls).toEqual([
        decision,
        ...(mode === "retry" ? [decision] : []),
        ...(multiple
          ? [["triage-chat", "second-request", { option_id: "build" }]]
          : []),
      ]),
    );
    expect(screen.queryByRole("group", { name: "wants to run" })).toBeNull();
    expect(
      await screen.findByRole("button", { name: "Chats, 1 working" }),
    ).toBeTruthy();
    expect((await chats.openChat("triage-chat")).items).toContainEqual(
      expect.objectContaining({
        id: "triage-request",
        state: "answered",
        outcome: `You chose "${option.label}"`,
      }),
    );
    await waitFor(() => expect(approval.isConnected).toBe(false));
    const inboxHeading = screen.getByRole("heading", { name: "Inbox" });
    expect(document.activeElement).toBe(inboxHeading);
    act(() =>
      chats.push("triage-chat", {
        kind: "response",
        id: "triage-response",
        at: "2026-11-16T00:01:00Z",
        text: "The board checks passed.",
        state: "complete",
      }),
    );
    expect(await screen.findByText("The board checks passed.")).toBeTruthy();
    expect(document.activeElement).toBe(inboxHeading);
    await user.keyboard("j");
    const next = await screen.findByRole("region", { name: "Inbox triage" });
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: /T-KQ1.*First.*waiting for you/ }),
    );
    expect(
      within(next).getByRole("button", { name: /Move to Done/ }),
    ).toBeTruthy();
    expect(screen.queryByRole("heading", { name: "Triage Chat" })).toBeNull();
    expect(screen.queryByRole("button", { name: /^Triage Chat/ })).toBeNull();
    expect(document.querySelector(".inbox")).toBe(queue);
    await user.keyboard("{Control>}{Enter}{/Control}");
    expect(await screen.findByText("Moved T-KQ1 to Done")).toBeTruthy();
    expect(ticket.status).toBe("Done");
    expect(document.querySelector(".inbox")).toBe(queue);
  },
);

test("Inbox triage reports accepting a review as one write", async () => {
  let first = {
    ...bulkTicket(1, { status: "In review" }),
    status_history_number: 12,
  };
  const timestamp = "2026-11-15T00:00:00Z";
  const entries = [
    {
      id: 201,
      reference: "T-KQ1",
      title: "First",
      kind: "status",
      from_value: "In progress",
      to_value: "In review",
      timestamp,
      editing_agent: "codex",
      read: false,
    },
  ];
  await renderBulk({
    attachment_workspace_id: () => "triage-test",
    latest_update: () => null,
    is_following: () => false,
    find_tickets: () => [first],
    show_ticket: () => first,
    ticket_history: () => [
      {
        kind: "status",
        from_value: "In progress",
        to_value: first.status,
        timestamp,
        editing_agent: "codex",
      },
    ],
    reminder: () => null,
    inbox_attention: () => ({
      entries,
      reviews: [
        {
          reference: "T-KQ1",
          status: first.status,
          status_history_number: first.status_history_number,
          current_review_entry_id: first.status === "In review" ? 201 : null,
          latest_status_change: {
            kind: "status",
            from_value: "In progress",
            to_value: first.status,
            timestamp,
            editing_agent: "codex",
          },
        },
      ],
      reminders: [],
    }),
    change_ticket: ({ patch }: { patch: { status: string } }) => {
      first = { ...first, status: patch.status };
      return first;
    },
  });
  fireEvent.click(screen.getByRole("button", { name: /^Inbox/ }));
  const flush = () =>
    act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
  await flush();
  const review = screen.getByRole("button", {
    name: /T-KQ1.*First.*waiting for you/,
  });
  review.focus();
  fireEvent.keyDown(review, { key: "j" });
  await flush();
  // Each write report reads the change token once.
  const before = viewportState.tokenCalls;
  fireEvent.keyDown(review, { key: "Enter", ctrlKey: true });
  await flush();
  await flush();
  expect(first.status).toBe("Done");
  expect(viewportState.tokenCalls - before).toBe(1);
});

test.each([true, false])(
  "Inbox triage says a deleted Ticket no longer exists instead of loading for good (still listed: %s)",
  async (stillListed) => {
    const first = {
      ...bulkTicket(1, { status: "In review" }),
      status_history_number: 12,
    };
    const timestamp = "2026-11-15T00:00:00Z";
    let gone = false;
    await renderBulk({
      attachment_workspace_id: () => "triage-gone",
      latest_update: () => null,
      is_following: () => false,
      find_tickets: () => (gone && !stillListed ? [] : [first]),
      show_ticket: () => {
        if (gone) throw { code: "not_found", message: "T-KQ1 was not found" };
        return first;
      },
      ticket_history: () => [
        {
          kind: "status",
          from_value: "In progress",
          to_value: "In review",
          timestamp,
          editing_agent: "codex",
        },
      ],
      reminder: () => null,
      inbox_attention: () => ({
        entries: [
          {
            id: 301,
            reference: "T-KQ1",
            title: "First",
            kind: "status",
            from_value: "In progress",
            to_value: "In review",
            timestamp,
            editing_agent: "codex",
            read: false,
          },
        ],
        reviews: [
          {
            reference: "T-KQ1",
            status: first.status,
            status_history_number: first.status_history_number,
            current_review_entry_id: 301,
            latest_status_change: {
              kind: "status",
              from_value: "In progress",
              to_value: "In review",
              timestamp,
              editing_agent: "codex",
            },
          },
        ],
        reminders: [],
      }),
    });
    fireEvent.click(screen.getByRole("button", { name: /^Inbox/ }));
    const flush = () =>
      act(async () => {
        await vi.advanceTimersByTimeAsync(0);
      });
    await flush();
    const review = screen.getByRole("button", {
      name: /T-KQ1.*First.*waiting for you/,
    });
    review.focus();
    fireEvent.keyDown(review, { key: "j" });
    await flush();
    const card = screen.getByRole("region", { name: "Inbox triage" });
    // Deleted elsewhere; the next change reads it as gone.
    gone = true;
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000);
    });
    await flush();
    expect(within(card).getByText("The Ticket no longer exists.")).toBeTruthy();
    expect(within(card).queryByText("The Ticket is still loading.")).toBeNull();
    // Nothing waits on the Ticket any more, so no placeholder stays.
    expect(card.querySelector('[data-slot="skeleton"]')).toBeNull();
  },
);

test("Inbox Retry preserves its operation identity and Undo restores Needs you after reload until a genuine later review", async () => {
  vi.useFakeTimers();
  let first = {
    ...bulkTicket(1, { status: "In review" }),
    status_history_number: 12,
  };
  const second = bulkTicket(2);
  const original = {
    kind: "status",
    from_value: "In progress",
    to_value: "In review",
    timestamp: "2020-01-01T00:00:00Z",
    editing_agent: "codex",
  };
  let transition = original;
  let entries = [
    { ...original, id: 401, reference: "T-KQ1", title: "First", read: false },
    {
      id: 402,
      reference: "T-KQ2",
      title: "Second",
      read: true,
      kind: "status",
      from_value: "update-second",
      to_value: "Done",
      timestamp: "2020-01-01T00:00:00Z",
      editing_agent: "codex",
    },
  ];
  const accepted = new Set<string>();
  let lostReply = true;
  bridge.invoke.mockImplementation(
    (command: string, args?: Record<string, unknown>) => {
      if (command === "find_tickets") return [first, second];
      if (command === "show_ticket")
        return args?.reference === "T-KQ1" ? first : second;
      if (command === "ticket_history")
        return args?.reference === "T-KQ1" ? [transition] : [];
      if (command === "inbox_attention")
        return {
          entries,
          reviews: [
            {
              reference: "T-KQ1",
              status: first.status,
              status_history_number: first.status_history_number,
              latest_status_change: transition,
              current_review_entry_id:
                first.status_history_number === 12 ? 401 : null,
              current_review_transition: transition,
            },
          ],
          reminders: [],
        };
      if (command === "set_inbox_read") {
        const ids = args?.ids as number[];
        entries = entries.map((entry) =>
          ids.includes(entry.id)
            ? { ...entry, read: args?.read as boolean }
            : entry,
        );
        return;
      }
      if (command === "change_ticket") {
        const id = args?.requestId as string;
        if (!accepted.has(id)) {
          accepted.add(id);
          const status = (args?.patch as { status: string }).status;
          transition = {
            kind: "status",
            from_value: first.status,
            to_value: status,
            timestamp: `2026-11-16T00:0${accepted.size}:00Z`,
            editing_agent: "local-person",
          };
          first = {
            ...first,
            status,
            status_history_number: first.status_history_number + 1,
          };
        }
        if (lostReply) {
          lostReply = false;
          throw new Error("The connection closed before its reply arrived.");
        }
        return first;
      }
      return bridgeDefault(command, args);
    },
  );
  const flush = () =>
    act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
  render(<App />);
  await flush();
  fireEvent.click(screen.getByRole("button", { name: /^Inbox/ }));
  await flush();
  const row = screen.getByRole("button", { name: /T-KQ1.*waiting for you/ });
  fireEvent.click(row);
  await flush();
  fireEvent.keyDown(row, { key: "Enter", ctrlKey: true });
  await flush();
  expect(first.status).toBe("Done");
  const failure = screen.getByRole("button", { name: "Retry" });
  entries = [
    {
      ...entries[1]!,
      id: 403,
      reference: "T-KQ3",
      title: "Live Ticket",
      kind: "status",
      to_value: "In progress",
      timestamp: "2026-11-16T00:00:00Z",
      read: false,
    },
    ...entries,
  ];
  await act(async () => {
    await vi.advanceTimersByTimeAsync(15000);
  });
  expect(
    screen.queryByRole("button", { name: /T-KQ3.*Live Ticket/ }),
  ).toBeNull();
  expect(screen.getByRole("button", { name: "Retry" })).toBe(failure);
  expect(row.closest("section")?.textContent).toContain("Needs you");
  fireEvent.click(failure);
  await flush();
  const writes = bridge.invoke.mock.calls.filter(
    ([command]) => command === "change_ticket",
  );
  expect((writes[0]?.[1] as { requestId: string }).requestId).toBe(
    (writes[1]?.[1] as { requestId: string }).requestId,
  );
  expect(accepted.size).toBe(1);
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await flush();
  expect(first.status).toBe("In review");
  expect(transition.editing_agent).toBe("local-person");
  expect(
    screen.getByRole("button", { name: "Inbox, 1 needs you" }),
  ).toBeTruthy();
  fireEvent.keyDown(row, { key: "j" });
  await flush();
  expect(
    screen
      .getByRole("button", { name: /T-KQ1.*waiting for you/ })
      .closest("section")?.textContent,
  ).toContain("Needs you");
  expect(
    screen.getByRole("button", { name: /T-KQ3.*Live Ticket/ }),
  ).toBeTruthy();
  cleanup();
  render(<App />);
  await flush();
  fireEvent.click(screen.getByRole("button", { name: /^Inbox/ }));
  await flush();
  expect(
    screen
      .getByRole("button", { name: /T-KQ1.*waiting for you/ })
      .closest("section")?.textContent,
  ).toContain("Needs you");
  transition = {
    ...transition,
    from_value: "Done",
    timestamp: "2026-11-16T01:00:00Z",
  };
  first = { ...first, status_history_number: first.status_history_number + 1 };
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(screen.getByText("You're all caught up")).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Inbox, 1 needs you" }),
  ).toBeNull();
  expect(screen.getByRole("button", { name: /T-KQ2.*Second/ })).toBeTruthy();
});

test("Undo of a review with no agent reports the restored status at once and never says it failed", async () => {
  vi.useFakeTimers();
  let first = {
    ...bulkTicket(1, { status: "In review" }),
    status_history_number: 12,
  };
  const second = bulkTicket(2);
  let transition = {
    kind: "status",
    from_value: "In progress",
    to_value: "In review",
    timestamp: "2020-01-01T00:00:00Z",
    // A status change from the CLI without `--agent`.
    editing_agent: null as string | null,
  };
  const entries = [
    { ...transition, id: 401, reference: "T-KQ1", title: "First", read: false },
  ];
  bridge.invoke.mockImplementation(
    (command: string, args?: Record<string, unknown>) => {
      if (command === "find_tickets") return [first, second];
      if (command === "show_ticket")
        return args?.reference === "T-KQ1" ? first : second;
      if (command === "ticket_history")
        return args?.reference === "T-KQ1" ? [transition] : [];
      if (command === "inbox_attention")
        return {
          entries,
          reviews: [
            {
              reference: "T-KQ1",
              status: first.status,
              status_history_number: first.status_history_number,
              latest_status_change: transition,
              current_review_entry_id:
                first.status_history_number === 12 ? 401 : null,
              current_review_transition: transition,
            },
          ],
          reminders: [],
        };
      if (command === "set_inbox_read") return;
      if (command === "change_ticket") {
        const status = (args?.patch as { status: string }).status;
        transition = {
          kind: "status",
          from_value: first.status,
          to_value: status,
          timestamp: "2026-11-16T00:00:00Z",
          editing_agent: null,
        };
        first = {
          ...first,
          status,
          status_history_number: first.status_history_number + 1,
        };
        return first;
      }
      return bridgeDefault(command, args);
    },
  );
  const flush = () =>
    act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
  render(<App />);
  await flush();
  fireEvent.click(screen.getByRole("button", { name: /^Inbox/ }));
  await flush();
  const row = screen.getByRole("button", { name: /T-KQ1.*First/ });
  fireEvent.click(row);
  await flush();
  const moveToDone = () =>
    within(screen.getByRole("region", { name: "Inbox triage" })).getByRole(
      "button",
      { name: /Move to Done/ },
    ) as HTMLButtonElement;
  fireEvent.keyDown(row, { key: "Enter", ctrlKey: true });
  await flush();
  expect(first.status).toBe("Done");
  expect(
    within(screen.getByRole("region", { name: "Inbox triage" })).getByText(
      "Moved to Done",
    ),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await flush();
  expect(first.status).toBe("In review");
  // The returned Undo revision authorizes the same card before the next poll.
  expect(moveToDone().disabled).toBe(false);
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
  fireEvent.click(moveToDone());
  await flush();
  expect(bridge.invoke).toHaveBeenCalledWith(
    "change_ticket",
    expect.objectContaining({
      patch: {
        status: "Done",
        expected_status: "In review",
        expected_status_history_number: 14,
      },
    }),
  );
});

test("Inbox opens an unlinked Chat directly and mark all read sends only real Inbox IDs", async () => {
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient, chatState } =
    await import("@/features/chats/mock-client");
  const chats = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "unlinked-approval",
          title: "Unlinked approval",
          activity: "idle",
          links: [],
        }),
      },
    ],
  });
  let read = false;
  bridge.invoke.mockImplementation(
    (command: string, args?: Record<string, unknown>) => {
      if (command === "inbox_attention")
        return {
          entries: [
            {
              id: 501,
              reference: "T-KQ1",
              title: "First",
              kind: "activity",
              from_value: "activity",
              to_value: "A new update",
              timestamp: "2026-11-16T00:00:00Z",
              editing_agent: "codex",
              read,
            },
          ],
          reviews: [],
          reminders: [],
        };
      if (command === "set_inbox_read") {
        read = args?.read as boolean;
        return;
      }
      return bridgeDefault(command, args);
    },
  );
  render(
    <ChatClientContext value={chats}>
      <App />
    </ChatClientContext>,
  );
  act(() =>
    chats.push("unlinked-approval", {
      kind: "request",
      id: "request",
      at: "2026-11-16T00:00:00Z",
      request: "approval",
      title: "wants to run",
      command: "npm test",
      options: [
        { id: "allow", label: "Allow once", approval_scope: "allow_once" },
      ],
      state: "pending",
      free_text: false,
    }),
  );
  await chats.markUnread("unlinked-approval");
  fireEvent.click(await screen.findByRole("button", { name: /^Inbox/ }));
  const approval = await screen.findByRole("button", {
    name: /^Unlinked approval/,
  });
  act(() =>
    reportWorkspaceFailure(
      "workspace_read_only",
      "The workspace is read-only.",
    ),
  );
  expect(
    (screen.getByRole("button", { name: "Mark all read" }) as HTMLButtonElement)
      .disabled,
  ).toBe(true);
  act(() => clearWorkspaceFailure());
  const chatRead = vi.spyOn(chats, "markRead");
  fireEvent.click(screen.getByRole("button", { name: "Mark all read" }));
  await vi.waitFor(() => expect(read).toBe(true));
  await vi.waitFor(() =>
    expect(chatRead).toHaveBeenCalledWith("unlinked-approval"),
  );
  const calls = bridge.invoke.mock.calls.filter(
    ([command]) => command === "set_inbox_read",
  );
  expect(calls.map(([, args]) => (args as { ids: number[] }).ids)).toEqual([
    [501],
  ]);
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await vi.waitFor(() => expect(read).toBe(false));
  // A Chat entry opens its Chat at the decision, with no triage card first.
  fireEvent.click(approval);
  expect(
    await screen.findByRole("heading", { name: "Unlinked approval" }),
  ).toBeTruthy();
  expect(screen.queryByRole("region", { name: "Inbox triage" })).toBeNull();
  expect(screen.getByRole("heading", { name: "Inbox" })).toBeTruthy();
});

test("Inbox holds approval, question and failed Chats and opens each beside the list", async () => {
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient, chatState } =
    await import("@/features/chats/mock-client");
  const at = "2026-11-16T00:00:00Z";
  const options = [{ id: "ok", label: "Allow once" }];
  const chats = createMockChatClient({
    chats: [
      {
        chat: chatState({ id: "approve", title: "Approval Chat" }),
        items: [
          {
            kind: "request",
            id: "r1",
            at,
            request: "approval",
            title: "wants to run",
            command: "npm test",
            options,
            state: "pending",
            free_text: false,
          },
        ],
      },
      {
        chat: chatState({ id: "ask", title: "Question Chat" }),
        items: [
          {
            kind: "request",
            id: "r2",
            at,
            request: "question",
            title: "Codex is asking you",
            subject: "Fail open or closed?",
            options,
            state: "pending",
            free_text: false,
          },
        ],
      },
      {
        chat: chatState({
          id: "broke",
          title: "Failed Chat",
          activity: "failed",
        }),
        items: [],
      },
      {
        chat: chatState({
          id: "busy",
          title: "Working Chat",
          activity: "working",
        }),
        items: [],
      },
    ],
  });
  bridge.invoke.mockImplementation(bridgeDefault);
  render(
    <ChatClientContext value={chats}>
      <App />
    </ChatClientContext>,
  );
  // One Needs you count in Inbox; Chats counts only what runs.
  fireEvent.click(
    await screen.findByRole("button", { name: "Inbox, 3 need you" }),
  );
  expect(screen.getByRole("button", { name: "Chats, 1 working" })).toBeTruthy();
  const row = (title: string) =>
    screen.findByRole("button", { name: new RegExp(`^${title}`) });
  // Each entry reads like its Chats row: the name, then the status word.
  expect((await row("Approval Chat")).textContent).toContain("Approval needed");
  expect((await row("Question Chat")).textContent).toContain("Question");
  expect((await row("Failed Chat")).textContent).toContain("Failed");
  expect(screen.queryByRole("button", { name: /^Working Chat/ })).toBeNull();
  for (const title of ["Question Chat", "Approval Chat", "Failed Chat"]) {
    fireEvent.click(await row(title));
    const heading = await screen.findByRole("heading", { name: title });
    expect(heading.closest("#detail")).toBeTruthy();
    expect(screen.queryByRole("region", { name: "Inbox triage" })).toBeNull();
    expect(
      (await row(title)).closest(".inbox-entry")?.getAttribute("aria-current"),
    ).toBe("true");
    expect(screen.getByRole("heading", { name: "Inbox" })).toBeTruthy();
  }
  // Seeing the failure takes it out of Needs you.
  await screen.findByRole("button", { name: "Inbox, 2 need you" });
});

test("a ticket opened from a Chat open beside the Inbox opens beside the same mounted Chat, and Escape returns the Inbox", async () => {
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient, chatState } =
    await import("@/features/chats/mock-client");
  const ticket = bulkTicket(1);
  const link = {
    kind: "ticket" as const,
    id: ticket.id,
    reference: ticket.reference,
    title: "First",
    status: "Todo",
  };
  const chats = createMockChatClient({
    records: [link],
    chats: [
      {
        chat: chatState({
          id: "inbox-beside",
          title: "Approve the first ticket",
          links: [link],
        }),
        items: [
          {
            kind: "request",
            id: "request",
            at: "2026-11-16T00:00:00Z",
            request: "approval",
            title: "wants to run",
            command: "npm test",
            options: [
              {
                id: "allow",
                label: "Allow once",
                approval_scope: "allow_once",
              },
            ],
            state: "pending",
            free_text: false,
          },
        ],
      },
    ],
  });
  bridge.invoke.mockImplementation(async (command, args) => {
    if (command === "find_tickets") return [ticket];
    if (command === "show_ticket") return ticket;
    return bridgeDefault(command, args);
  });
  render(
    <ChatClientContext value={chats}>
      <App />
    </ChatClientContext>,
  );
  const inbox = await screen.findByRole("button", { name: /^Inbox/ });
  fireEvent.click(inbox);
  fireEvent.click(
    await screen.findByRole("button", { name: /^Approve the first ticket/ }),
  );
  const trigger = await openLinkedTicketFromHeader("T-KQ1", "First");

  const heading = await screen.findByRole("heading", { name: "T-KQ1" });
  expect(document.activeElement).toBe(heading);
  // The Inbox list steps aside; Inbox stays the current destination.
  expect(inbox.getAttribute("aria-current")).toBe("page");
  // The list stays mounted with its scroll; CSS steps it aside.
  expect(
    document
      .querySelector(".ticket-workspace")
      ?.hasAttribute("data-chat-beside"),
  ).toBe(true);
  // The Chat stays mounted with its pending approval and hides beside-inapplicable header toggles.
  expect(trigger).toBeTruthy();
  expect(screen.queryByRole("button", { name: /^Details/ })).toBeNull();
  expect(screen.queryByRole("button", { name: /^Tabs/ })).toBeNull();
  expect(screen.queryByRole("button", { name: "Close Chat" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Expand Chat" })).toBeNull();
  expect(
    screen.queryByRole("group", { name: "Position in the list" }),
  ).toBeNull();
  expect(screen.queryByRole("button", { name: "Next entry" })).toBeNull();

  fireEvent.keyDown(heading, { key: "Escape" });
  expect(await screen.findByRole("heading", { name: "Inbox" })).toBeTruthy();
  expect(screen.queryByRole("heading", { name: "T-KQ1" })).toBeNull();
  expect(inbox.getAttribute("aria-current")).toBe("page");
  expect(
    screen.getByRole("heading", { name: "Approve the first ticket" }),
  ).toBeTruthy();
  fireEvent.keyDown(screen.getByRole("button", { name: "Chat actions" }), {
    key: "Enter",
  });
  expect(
    await screen.findByRole("menuitem", { name: "Close Chat" }),
  ).toBeTruthy();
});

test("a Plan's report row takes J, K and E as the other Inbox rows do", async () => {
  let seen: string | null = null;
  const at = "2026-11-16T00:00:00Z";
  bridge.invoke.mockImplementation(
    (command: string, args?: Record<string, unknown>) => {
      if (command === "waiting_plan_reports")
        return [
          {
            plan_id: "p1",
            plan_name: "Launch",
            report: "report-1",
            brief: "It exports.",
            written_at: at,
            agent: "Folio",
          },
        ];
      if (command === "plan_record")
        return {
          ...(bridgeDefault(command, args) as object),
          plan_id: "p1",
          latest_update: {
            activity_id: "update-1",
            brief: { text: "It exports.", truncated: false },
            reported_at: at,
            updated_at: at,
            editing_agent: "Folio",
            supporting_document_id: null,
          },
          seen_through: seen,
          unread: seen === null,
        };
      if (command === "mark_plan_updates_read") {
        seen = args?.through as string;
        return null;
      }
      if (command === "mark_plan_updates_unread") {
        seen = null;
        return null;
      }
      // J onto the entry opens its ticket beside the list.
      if (command === "show_ticket") return bulkTicket(1);
      if (command === "inbox_attention")
        return {
          entries: [
            {
              id: 501,
              reference: "T-KQ1",
              title: "First",
              kind: "activity",
              from_value: "activity",
              to_value: "A new update",
              timestamp: at,
              editing_agent: "codex",
              read: true,
            },
          ],
          reviews: [],
          reminders: [],
        };
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /^Inbox/ }));
  const report = await screen.findByRole("button", {
    name: /^Launch.*Unread/,
  });

  fireEvent.keyDown(report, { key: "e" });
  await vi.waitFor(() => expect(seen).toBe(at));
  await vi.waitFor(() => expect(report.textContent).not.toContain("Unread"));
  fireEvent.keyDown(report, { key: "e" });
  await vi.waitFor(() => expect(seen).toBeNull());

  const row = report.closest(".inbox-entry")!;
  fireEvent.keyDown(report, { key: "j" });
  await vi.waitFor(() => expect(row.getAttribute("aria-current")).toBe("true"));
  fireEvent.keyDown(report, { key: "j" });
  const entry = await screen.findByRole("button", { name: /T-KQ1.*First/ });
  await vi.waitFor(() =>
    expect(entry.closest(".inbox-entry")!.getAttribute("aria-current")).toBe(
      "true",
    ),
  );
  fireEvent.keyDown(entry, { key: "k" });
  await vi.waitFor(() => expect(row.getAttribute("aria-current")).toBe("true"));
  expect(document.activeElement).toBe(report);
});
