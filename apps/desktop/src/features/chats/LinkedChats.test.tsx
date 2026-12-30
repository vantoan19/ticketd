// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import {
  ChatClientContext,
  type LinkedRecord,
  type TranscriptItem,
} from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { LinkedChats } from "@/features/chats/LinkedChats";
import {
  chatState,
  createMockChatClient,
  type MockChat,
} from "@/features/chats/mock-client";
import { useChatFeature } from "@/features/chats/use-chats";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

afterEach(cleanup);

const ticket: LinkedRecord = {
  kind: "ticket",
  id: "t1",
  reference: "T-KQ12",
  title: "Login rate limits",
  status: "In progress",
};
const at = "2026-11-10T10:00:00Z";
const approval: TranscriptItem = {
  id: "req-1",
  at,
  kind: "request",
  request: "approval",
  title: "Codex wants to run",
  subject: "npm test",
  options: [{ id: "once", label: "Allow once", approval_scope: "allow_once" }],
  free_text: false,
  state: "pending",
};

/** The last Chat request, written out where the test can read it. */
function Requests() {
  const request = useChatFeature().chatRequest?.request ?? null;
  return <output aria-label="Requested">{JSON.stringify(request)}</output>;
}
const requested = () =>
  JSON.parse(
    screen.getByRole("status", { name: "Requested" }).textContent || "null",
  ) as unknown;

function show(
  chats: MockChat[],
  subAgentLinks?: { chatId: string; subAgentId: string; ticketId: string }[],
  hideEmpty?: boolean,
) {
  const client = createMockChatClient({
    chats,
    ...(subAgentLinks && { subAgentLinks }),
  });
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <Requests />
        <LinkedChats
          ticket={{
            id: "t1",
            reference: "T-KQ12",
            title: "Login rate limits",
            status: "In progress",
            trashed: false,
          }}
          folder="/work/api"
          {...(hideEmpty !== undefined && { hideEmpty })}
        />
      </ChatProvider>
    </ChatClientContext>,
  );
  return client;
}

test("the Chats line names how many and the top-ranked status, and opens a Chat with the way back", async () => {
  show([
    {
      chat: chatState({ id: "a", title: "Tidy limiter", links: [ticket] }),
      updated_at: "2026-11-10T09:00:00Z",
    },
    {
      chat: chatState({
        id: "b",
        title: "Fix the lockout",
        activity: "waiting",
        links: [ticket],
      }),
      items: [approval],
      updated_at: "2026-11-10T09:30:00Z",
    },
    { chat: chatState({ id: "c", title: "Unrelated" }) },
  ]);
  const line = await screen.findByRole("button", {
    name: "Chats: 2, Approval needed",
  });
  expect(line.getAttribute("aria-haspopup")).toBe("menu");
  fireEvent.keyDown(line, { key: "Enter" });
  const item = await screen.findByRole("menuitem", {
    name: "Fix the lockout, Codex, Approval needed",
  });
  expect(screen.queryByText("Unrelated")).toBeNull();
  fireEvent.click(item);
  expect(requested()).toEqual({
    kind: "open",
    chatId: "b",
    retention: "active",
    from: "T-KQ12",
  });
});

test("a Chat marked unread after its reply says Done on the line, not the reply", async () => {
  const client = show([
    {
      chat: chatState({ id: "a", title: "Tidy limiter", links: [ticket] }),
      items: [
        {
          id: "r1",
          at,
          kind: "response",
          text: "Appended verified to hello.txt, then ran ls.",
          state: "complete",
        },
      ],
    },
  ]);
  await client.markUnread("a");
  const line = await screen.findByRole("button", { name: "Chats: 1, Done" });
  expect(line.textContent).toBe("1 Chat·Done");
  // The menu is one flat row per Chat: mark, title, then the status word.
  fireEvent.keyDown(line, { key: "Enter" });
  const item = await screen.findByRole("menuitem", {
    name: "Tidy limiter, Codex, Done",
  });
  expect(item.textContent).toBe("Tidy limiterDone");
});

test("Chat about this ticket asks for New Chat with the ticket and its Project's folder", async () => {
  show([]);
  fireEvent.click(
    await screen.findByRole("button", { name: "Chat about this ticket" }),
  );
  await waitFor(() =>
    expect(requested()).toEqual({
      kind: "new",
      start: { ticket, folder: "/work/api" },
    }),
  );
  expect(screen.queryByRole("button", { name: /^Chats:/ })).toBeNull();
});

test("unified Chats menu mixes direct Chats and linked sub-agents, opening sub-agents directly", async () => {
  show(
    [
      {
        chat: chatState({
          id: "c-direct",
          title: "Investigate PKCE redirect URI",
          links: [ticket],
        }),
        updated_at: "2026-11-10T09:00:00Z",
      },
      {
        chat: chatState({
          id: "c-plan",
          title: "Plan & implement Named Codex accounts",
          sub_agents: [
            {
              id: "sa-run",
              title: "Review PKCE schema diff",
              status: "running",
              started_at: "2026-11-10T09:30:00Z",
              runs: 1,
              steps_count: 0,
              files_changed: 0,
              capabilities: {
                brief: true,
                text: true,
                reasoning: true,
                model: true,
                end: true,
                stop: true,
                resume: true,
                direct_message: false,
              },
            },
            {
              id: "sa-done",
              title: "Verify callback error codes",
              status: "completed",
              started_at: "2026-11-10T08:00:00Z",
              ended_at: "2026-11-10T08:15:00Z",
              runs: 1,
              steps_count: 0,
              files_changed: 0,
              capabilities: {
                brief: true,
                text: true,
                reasoning: true,
                model: true,
                end: true,
                stop: true,
                resume: true,
                direct_message: false,
              },
            },
          ],
        }),
        updated_at: "2026-11-10T09:30:00Z",
      },
    ],
    [
      { chatId: "c-plan", subAgentId: "sa-run", ticketId: "t1" },
      { chatId: "c-plan", subAgentId: "sa-done", ticketId: "t1" },
    ],
  );
  const line = await screen.findByRole("button", {
    name: "Chats: 3, Working",
  });
  fireEvent.keyDown(line, { key: "Enter" });

  expect(
    await screen.findByRole("menuitem", {
      name: "Investigate PKCE redirect URI, Codex, Idle",
    }),
  ).toBeTruthy();
  const runningItem = screen.getByRole("menuitem", {
    name: "Review PKCE schema diff, Sub-agent in Plan & implement Named Codex accounts, Working",
  });
  expect(runningItem.textContent).toContain(
    "in Plan & implement Named Codex accounts",
  );
  expect(runningItem.querySelector(".ui-spin")).not.toBeNull();
  const completedItem = screen.getByRole("menuitem", {
    name: "Verify callback error codes, Sub-agent in Plan & implement Named Codex accounts, Completed",
  });
  expect(completedItem.textContent).toContain("Completed");

  fireEvent.click(runningItem);
  expect(requested()).toEqual({
    kind: "open",
    chatId: "c-plan",
    retention: "active",
    from: "T-KQ12",
    subAgent: "sa-run",
  });
});

test("sub-agent approval uses StatusLabel and failed sub-agent marks data-failed", async () => {
  show(
    [
      {
        chat: chatState({
          id: "c-sub",
          title: "Parent Chat",
          sub_agents: [
            {
              id: "sa-ask",
              title: "Ask before migrating",
              status: "running",
              started_at: "2026-11-10T09:30:00Z",
              runs: 1,
              steps_count: 0,
              files_changed: 0,
              capabilities: {
                brief: true,
                text: true,
                reasoning: true,
                model: true,
                end: true,
                stop: true,
                resume: true,
                direct_message: false,
              },
            },
            {
              id: "sa-fail",
              title: "Run smoke suite",
              status: "failed",
              started_at: "2026-11-10T08:00:00Z",
              ended_at: "2026-11-10T08:15:00Z",
              runs: 1,
              steps_count: 0,
              files_changed: 0,
              capabilities: {
                brief: true,
                text: true,
                reasoning: true,
                model: true,
                end: true,
                stop: true,
                resume: true,
                direct_message: false,
              },
            },
          ],
        }),
        items: [{ ...approval, owner: "sa-ask" }],
        updated_at: "2026-11-10T09:30:00Z",
      },
    ],
    [
      { chatId: "c-sub", subAgentId: "sa-ask", ticketId: "t1" },
      { chatId: "c-sub", subAgentId: "sa-fail", ticketId: "t1" },
    ],
  );
  const line = await screen.findByRole("button", {
    name: "Chats: 2, Approval needed",
  });
  fireEvent.keyDown(line, { key: "Enter" });

  const askItem = await screen.findByRole("menuitem", {
    name: "Ask before migrating, Sub-agent in Parent Chat, Approval needed",
  });
  expect(askItem.querySelector('[data-slot="status-label"]')).not.toBeNull();
  expect(askItem.textContent).toContain("Approval needed");

  const failItem = screen.getByRole("menuitem", {
    name: "Run smoke suite, Sub-agent in Parent Chat, Failed",
  });
  expect(failItem.querySelector("[data-failed]")).not.toBeNull();
  expect(failItem.textContent).toContain("Failed");
});

test("hideEmpty hides LinkedChats when no Chats or sub-agents are linked", async () => {
  const client = show([], undefined, true);
  await client.linkedTo({ kind: "ticket", id: "t1" });
  await waitFor(() => expect(screen.queryByText("Loading Chats…")).toBeNull());
  expect(
    screen.queryByRole("button", { name: "Chat about this ticket" }),
  ).toBeNull();
  expect(screen.queryByRole("button", { name: /^Chats:/ })).toBeNull();
});

test("hideEmpty keeps read failures visible and Retryable", async () => {
  const client = createMockChatClient({ chats: [] });
  let shouldFail = true;
  const linkedSpy = vi
    .spyOn(client, "linkedTo")
    .mockImplementation(async () => {
      if (shouldFail) {
        throw new Error("Chats storage temporarily unavailable");
      }
      return [];
    });
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <Requests />
        <LinkedChats
          ticket={{
            id: "t1",
            reference: "T-KQ12",
            title: "Login rate limits",
            status: "In progress",
            trashed: false,
          }}
          folder="/work/api"
          hideEmpty
        />
      </ChatProvider>
    </ChatClientContext>,
  );

  expect(await screen.findByRole("alert")).toBeTruthy();
  expect(screen.getByText("Couldn't load Chats")).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Chat about this ticket" }),
  ).toBeNull();
  shouldFail = false;
  const callsBeforeRetry = linkedSpy.mock.calls.length;
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  expect(linkedSpy.mock.calls.length).toBeGreaterThan(callsBeforeRetry);
});

test("Loading Chats waits 300 ms before appearing", async () => {
  vi.useFakeTimers();
  try {
    const client = createMockChatClient({ chats: [] });
    let finish!: (rows: never[]) => void;
    vi.spyOn(client, "linkedTo").mockImplementation(
      () => new Promise((resolve) => (finish = resolve)),
    );
    render(
      <ChatClientContext value={client}>
        <ChatProvider>
          <Requests />
          <LinkedChats
            ticket={{
              id: "t1",
              reference: "T-KQ12",
              title: "Login rate limits",
              status: "In progress",
              trashed: false,
            }}
            folder="/work/api"
          />
        </ChatProvider>
      </ChatClientContext>,
    );
    act(() => void vi.advanceTimersByTime(299));
    expect(screen.queryByText("Loading Chats…")).toBeNull();
    act(() => void vi.advanceTimersByTime(1));
    expect(screen.getByText("Loading Chats…")).toBeTruthy();

    await act(async () => finish([]));
    expect(screen.queryByText("Loading Chats…")).toBeNull();
  } finally {
    vi.useRealTimers();
  }
});
