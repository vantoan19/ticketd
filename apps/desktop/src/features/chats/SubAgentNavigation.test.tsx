// @vitest-environment jsdom
import { TestReads } from "@/lib/workspace-reads/testing";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import userEvent from "@testing-library/user-event";
import { closeBackLayer } from "@/lib/back-layers";
import { ChatClientContext } from "@/features/chats/client";
import { deepApprovalChat } from "@/features/chats/sub-agent-part-fixtures";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatsView } from "@/features/chats/ChatsView";
import { useChatFeature } from "@/features/chats/use-chats";
import { TicketNavigation } from "@/features/tickets/navigation";
import type { ChatRequest } from "@/features/chats/ticket-chat";
import {
  chatState,
  createMockChatClient,
  type MockChat,
} from "@/features/chats/mock-client";
import {
  codexChat,
  subAgentFixtures,
} from "@/features/chats/sub-agent-fixtures";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const resizeListeners = new Map<Element, ResizeObserverCallback[]>();
window.ResizeObserver = class {
  constructor(private callback: ResizeObserverCallback) {}
  observe(target: Element) {
    const callbacks = resizeListeners.get(target) ?? [];
    callbacks.push(this.callback);
    resizeListeners.set(target, callbacks);
  }
  unobserve() {}
  disconnect() {}
};
function resize(target: Element, width: number) {
  Object.defineProperty(target, "clientWidth", {
    configurable: true,
    value: width,
  });
  act(() => {
    for (const callback of resizeListeners.get(target) ?? []) {
      callback(
        [{ target, contentRect: { width } } as ResizeObserverEntry],
        {} as ResizeObserver,
      );
    }
  });
}

afterEach(() => {
  cleanup();
  localStorage.clear();
  resizeListeners.clear();
});

/** Stands in for the ticket page: asks Chat to open an agent. */
function Asker({
  request,
  label = "Ask to open",
}: {
  request: ChatRequest;
  label?: string;
}) {
  const { requestChat } = useChatFeature();
  return (
    <button type="button" onClick={() => requestChat(request)}>
      {label}
    </button>
  );
}

function show(chat: MockChat, request: ChatRequest, then?: ChatRequest) {
  const client = createMockChatClient({ chats: [chat] });
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <Asker request={request} />
        {then && <Asker request={then} label="Then ask to open the Chat" />}
        <TestReads>
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );
  return client;
}

/** Asks when the Chat list is ready. */
async function ask(title: string) {
  await screen.findByRole("button", { name: new RegExp(`^${title}`) });
  fireEvent.click(screen.getByRole("button", { name: "Ask to open" }));
}

test("opening a sub-agent from outside lands in its view, and Back returns to the Chat", async () => {
  const chat = subAgentFixtures().running;
  show(chat, {
    kind: "open",
    chatId: chat.chat.id,
    retention: "active",
    from: "T-KQ29",
    subAgent: "sa-tests",
  });
  await ask(chat.chat.title);
  expect(
    await screen.findByRole("heading", { name: "Check limiter test coverage" }),
  ).toBeTruthy();
  // The Chat stays selected in the list while its sub-agent's view is open.
  const selected = screen
    .getAllByRole("button")
    .find((one) => one.getAttribute("aria-current") === "true");
  expect(selected?.textContent).toContain(chat.chat.title);
  const pane = screen
    .getByRole("heading", { name: "Check limiter test coverage" })
    .closest("section") as HTMLElement;
  fireEvent.click(
    within(pane).getByRole("button", { name: `Back to ${chat.chat.title}` }),
  );
  const heading = await screen.findByRole("heading", { name: chat.chat.title });
  expect(heading).toBeTruthy();
  expect(
    screen.queryByRole("heading", { name: "Check limiter test coverage" }),
  ).toBeNull();
  // Back from the Chat still goes to the ticket it was opened from.
  expect(screen.getByRole("button", { name: /T-KQ29/ })).toBeTruthy();
});

test("a nested sub-agent opens with its parent in the crumbs", async () => {
  const chat = codexChat();
  show(chat, {
    kind: "open",
    chatId: chat.chat.id,
    retention: "active",
    subAgent: "sa-pay-tests",
  });
  await ask(chat.chat.title);
  const heading = await screen.findByRole("heading", {
    name: "Run the payment tests",
  });
  const pane = heading.closest("section") as HTMLElement;
  expect(
    within(pane).getByRole("button", { name: /Update the refund calls/ }),
  ).toBeTruthy();
  fireEvent.click(
    within(pane).getByRole("button", { name: /Update the refund calls/ }),
  );
  expect(
    await screen.findByRole("heading", { name: "Update the refund calls" }),
  ).toBeTruthy();
});

test("opening the Chat itself leaves a sub-agent's view", async () => {
  const chat = subAgentFixtures().running;
  const base = {
    kind: "open",
    chatId: chat.chat.id,
    retention: "active",
  } as const;
  show(chat, { ...base, subAgent: "sa-tests" }, base);
  await ask(chat.chat.title);
  await screen.findByRole("heading", { name: "Check limiter test coverage" });
  fireEvent.click(
    screen.getByRole("button", { name: "Then ask to open the Chat" }),
  );
  expect(
    await screen.findByRole("heading", { name: chat.chat.title }),
  ).toBeTruthy();
  expect(
    screen.queryByRole("heading", { name: "Check limiter test coverage" }),
  ).toBeNull();
});

test("a notification for the Chat leaves a sub-agent's view for the Chat", async () => {
  const chat = subAgentFixtures().running;
  const client = show(chat, {
    kind: "open",
    chatId: chat.chat.id,
    retention: "active",
    subAgent: "sa-tests",
  });
  await ask(chat.chat.title);
  await screen.findByRole("heading", { name: "Check limiter test coverage" });
  act(() => client.requestOpen({ chat_id: chat.chat.id, retention: "active" }));
  expect(
    await screen.findByRole("heading", { name: chat.chat.title }),
  ).toBeTruthy();
  expect(
    screen.queryByRole("heading", { name: "Check limiter test coverage" }),
  ).toBeNull();
});

test("a sub-agent the Chat does not know leaves the Chat open", async () => {
  const chat = subAgentFixtures().running;
  show(chat, {
    kind: "open",
    chatId: chat.chat.id,
    retention: "active",
    subAgent: "sa-gone",
  });
  await ask(chat.chat.title);
  expect(
    await screen.findByRole("heading", { name: chat.chat.title }),
  ).toBeTruthy();
});

test("opening a sub-agent from a Ticket shows a 1-click Back crumb to the Ticket before the Chat crumb", async () => {
  const chat = subAgentFixtures().running;
  const openTicket = vi.fn();
  const client = createMockChatClient({ chats: [chat] });
  render(
    <TicketNavigation.Provider value={openTicket}>
      <ChatClientContext value={client}>
        <ChatProvider>
          <Asker
            request={{
              kind: "open",
              chatId: chat.chat.id,
              retention: "active",
              from: "T-KQ29",
              subAgent: "sa-tests",
            }}
          />
          <TestReads>
            <ChatsView />
          </TestReads>
        </ChatProvider>
      </ChatClientContext>
    </TicketNavigation.Provider>,
  );
  await ask(chat.chat.title);
  const heading = await screen.findByRole("heading", {
    name: "Check limiter test coverage",
  });
  const pane = heading.closest("section") as HTMLElement;
  const backToTicket = within(pane).getByRole("button", {
    name: "Back to T-KQ29",
  });
  expect(
    within(pane).getByRole("button", { name: `Back to ${chat.chat.title}` }),
  ).toBeTruthy();
  fireEvent.click(backToTicket);
  expect(openTicket).toHaveBeenCalledWith("T-KQ29");
});

test("the window's Back closes a sub-agent's view only while the Chat is on screen", async () => {
  const chat = subAgentFixtures().running;
  const client = createMockChatClient({ chats: [chat] });
  const tree = (active: boolean) => (
    <ChatClientContext value={client}>
      <ChatProvider>
        <Asker
          request={{
            kind: "open",
            chatId: chat.chat.id,
            retention: "active",
            subAgent: "sa-tests",
          }}
        />
        <TestReads>
          <ChatsView active={active} />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>
  );
  const { rerender } = render(tree(true));
  await ask(chat.chat.title);
  await screen.findByRole("heading", { name: "Check limiter test coverage" });

  rerender(tree(false));
  // A hidden Chat holds no layer: Back leaves the destination instead.
  expect(closeBackLayer()).toBe(false);

  rerender(tree(true));
  act(() => void expect(closeBackLayer()).toBe(true));
  expect(
    await screen.findByRole("heading", { name: chat.chat.title }),
  ).toBeTruthy();
});

test("the window's Back leaves a sub-agent's view to the ticket beside its Chat", async () => {
  const chat = subAgentFixtures().running;
  const client = createMockChatClient({ chats: [chat] });
  const tree = (beside: string | null) => (
    <ChatClientContext value={client}>
      <ChatProvider>
        <Asker
          request={{
            kind: "open",
            chatId: chat.chat.id,
            retention: "active",
            subAgent: "sa-tests",
          }}
        />
        <TestReads>
          <ChatsView beside={beside} onBeside={() => {}} />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>
  );
  const { rerender } = render(tree(null));
  await ask(chat.chat.title);
  await screen.findByRole("heading", { name: "Check limiter test coverage" });

  // The ticket closes first, and that is the window's own step, so no layer
  // shows under it: stacked, the Chat is not even on screen.
  rerender(tree("T-KQ1"));
  expect(closeBackLayer()).toBe(false);

  rerender(tree(null));
  act(() => void expect(closeBackLayer()).toBe(true));
});

test("a deep approval remains visible in the L2 thread guide and marks collapsed Chat details", async () => {
  const chat = deepApprovalChat();
  show(chat, { kind: "open", chatId: chat.chat.id, retention: "active" });
  await ask(chat.chat.title);
  fireEvent.click(await screen.findByRole("button", { name: /^Details/ }));

  const sidebar = within(
    await screen.findByRole("complementary", { name: "Chat details" }),
  );
  expect(
    sidebar.queryByRole("button", {
      name: "Collapse Review request scheduling",
    }),
  ).toBeNull();
  const leaf = sidebar.getByRole("button", {
    name: /Check edge-case clock skew.*approval needed/i,
  });
  expect(leaf.closest(".rail-sublist")).toBeTruthy();
  expect(leaf.querySelector('[data-tone="attention"]')).toBeTruthy();
  expect(within(leaf).getByText("Review")).toBeTruthy();

  fireEvent.click(
    screen.getByRole("button", { name: /^Details/, pressed: true }),
  );
  const toggle = screen.getByRole("button", {
    name: /Details.*approval needed/i,
  });
  expect(toggle.querySelector('[data-tone="attention"]')).toBeTruthy();
  expect(
    screen
      .getByRole("button", {
        name: new RegExp(`^${chat.chat.title}.*Approval needed`),
      })
      .querySelector('[data-tone="attention"]'),
  ).toBeTruthy();
});

test("Agents filters keep deep parents and finished top-level branches fold into one line", async () => {
  const chat = deepApprovalChat();
  const first = chat.chat.sub_agents[0]!;
  chat.chat.sub_agents.push(
    ...Array.from({ length: 7 }, (_, index) => ({
      ...first,
      id: `finished-${index}`,
      title: `Finished review ${index + 1}`,
      ended_at: new Date(1_700_000_000_000 + index * 1000).toISOString(),
    })),
  );
  show(chat, { kind: "open", chatId: chat.chat.id, retention: "active" });
  await ask(chat.chat.title);
  fireEvent.click(await screen.findByRole("button", { name: /^Details/ }));
  const sidebar = within(
    await screen.findByRole("complementary", { name: "Chat details" }),
  );
  expect(
    sidebar.queryByRole("button", { name: /^Finished review/ }),
  ).toBeNull();
  fireEvent.click(sidebar.getByRole("button", { name: /^\d+ finished$/ }));
  expect(
    sidebar.getAllByRole("button", { name: /^Finished review/ }),
  ).toHaveLength(7);

  expect(sidebar.queryByRole("radio", { name: /needs you/i })).toBeNull();
  fireEvent.click(sidebar.getByRole("radio", { name: "Live" }));
  expect(
    sidebar.queryByRole("button", { name: /^Finished review/ }),
  ).toBeNull();
  expect(
    sidebar.getByRole("button", { name: /^Review request scheduling/ }),
  ).toBeTruthy();
  expect(
    sidebar.getByRole("button", { name: /^Check edge-case clock skew/ }),
  ).toBeTruthy();
});

test("ChatBreadcrumbs reserves space for a leading Ticket crumb when checking ancestor overflow", async () => {
  const base = deepApprovalChat();
  // deepApprovalChat's `review-2` has 1 ancestor (`review-1`, "Review request scheduling").
  show(base, {
    kind: "open",
    chatId: base.chat.id,
    retention: "active",
    from: "T-KQ29",
    subAgent: "review-2",
  });
  await ask(base.chat.title);
  await screen.findByRole("heading", { name: "Verify Retry-After headers" });
  const breadcrumbs = screen.getByRole("navigation", {
    name: "Conversation path",
  });
  expect(
    within(breadcrumbs).getByRole("button", {
      name: "Back to T-KQ29",
    }),
  ).toBeTruthy();

  // At 300px without a Ticket crumb, 1 ancestor stays expanded (300 >= 180 + 86);
  // with a Ticket crumb reserving space, the ancestor collapses cleanly.
  resize(breadcrumbs, 300);
  expect(
    within(breadcrumbs).getByRole("button", { name: "Show 1 ancestor" }),
  ).toBeTruthy();
  expect(
    within(breadcrumbs).queryByRole("button", {
      name: "Back to Review request scheduling",
    }),
  ).toBeNull();

  // Re-check 300px without `from` using a separate render so contrast is explicit.
  cleanup();
  show(base, {
    kind: "open",
    chatId: base.chat.id,
    retention: "active",
    subAgent: "review-2",
  });
  await ask(base.chat.title);
  await screen.findByRole("heading", { name: "Verify Retry-After headers" });
  const plainBreadcrumbs = screen.getByRole("navigation", {
    name: "Conversation path",
  });
  resize(plainBreadcrumbs, 300);
  expect(
    within(plainBreadcrumbs).getByRole("button", {
      name: "Back to Review request scheduling",
    }),
  ).toBeTruthy();
});

test("Tree Switch offers the whole path at L5, keeps hidden ancestors reachable and Escape returns to Main Chat", async () => {
  const user = userEvent.setup();
  const chat = deepApprovalChat();
  show(chat, { kind: "open", chatId: chat.chat.id, retention: "active" });
  await ask(chat.chat.title);
  const detailsToggle = await screen.findByRole("button", { name: /^Details/ });
  if (detailsToggle.getAttribute("aria-pressed") !== "true") {
    fireEvent.click(detailsToggle);
  }
  const sidebar = within(
    await screen.findByRole("complementary", { name: "Chat details" }),
  );
  fireEvent.click(
    sidebar.getByRole("button", { name: /^Check edge-case clock skew/ }),
  );
  const heading = await screen.findByRole("heading", {
    name: "Check edge-case clock skew",
  });
  const breadcrumbs = screen.getByRole("navigation", {
    name: "Conversation path",
  });
  const crumbs = within(breadcrumbs);
  expect(
    crumbs
      .getAllByRole("button")
      .map((button) => button.getAttribute("aria-label")),
  ).toEqual([
    `Back to ${chat.chat.title}`,
    "Back to Review request scheduling",
    "Back to Verify Retry-After headers",
    "Back to Inspect fetch wrapper retries",
    "Back to Patch retry jitter bounds",
  ]);
  expect(crumbs.getByText("Sub-agent")).toBeTruthy();

  resize(breadcrumbs, 290);
  expect(
    crumbs.getByRole("button", { name: `Back to ${chat.chat.title}` }),
  ).toBeTruthy();
  const overflow = crumbs.getByRole("button", { name: "Show 4 ancestors" });
  fireEvent.keyDown(overflow, { key: "Enter" });
  const menu = await screen.findByRole("menu");
  expect(within(menu).getAllByRole("menuitem")[0]?.textContent).toBe(
    "Review request scheduling",
  );
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("menu")).toBeNull();
  expect(heading.isConnected).toBe(true);

  resize(breadcrumbs, 112);
  expect(crumbs.getAllByRole("button")).toHaveLength(1);
  fireEvent.keyDown(crumbs.getByRole("button", { name: "Show 4 ancestors" }), {
    key: "Enter",
  });
  expect(
    within(await screen.findByRole("menu")).getByRole("menuitem", {
      name: chat.chat.title,
    }),
  ).toBeTruthy();
  fireEvent.click(
    await within(await screen.findByRole("menu")).findByRole("menuitem", {
      name: "Verify Retry-After headers",
    }),
  );
  const ancestor = await screen.findByRole("heading", {
    name: "Verify Retry-After headers",
  });
  expect(menu.isConnected).toBe(false);
  fireEvent.keyDown(ancestor, { key: "Escape" });
  expect(
    await screen.findByRole("heading", { name: chat.chat.title }),
  ).toBeTruthy();
});

test("Chat details opens as a drawer at 460 px, and Escape closes it before leaving the child", async () => {
  const user = userEvent.setup();
  const chat = deepApprovalChat();
  show(chat, {
    kind: "open",
    chatId: chat.chat.id,
    retention: "active",
    subAgent: "review-5",
  });
  const workspace = document.querySelector(".plan-workspace")!;
  resize(workspace, 460);
  await ask(chat.chat.title);
  await screen.findByRole("heading", { name: "Check edge-case clock skew" });
  resize(document.querySelector(".chat-layout")!, 460);
  expect(
    screen.queryByRole("complementary", { name: "Chat details" }),
  ).toBeNull();
  expect(screen.queryByRole("dialog", { name: "Chat details" })).toBeNull();

  const toggle = screen.getByRole("button", { name: /^Details/ });
  await user.click(toggle);
  const drawer = await screen.findByRole("dialog", { name: "Details" });
  expect(
    within(drawer)
      .getByRole("button", { name: /^Check edge-case clock skew/ })
      .getAttribute("aria-current"),
  ).toBe("true");
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("dialog", { name: "Details" })).toBeNull();
  expect(
    screen.getByRole("heading", { name: "Check edge-case clock skew" }),
  ).toBeTruthy();
  expect(document.activeElement).toBe(toggle);
  await user.keyboard("{Escape}");
  expect(
    await screen.findByRole("heading", { name: chat.chat.title }),
  ).toBeTruthy();
});

test("can close the Chat from the … menu in a narrow sub-agent page", async () => {
  const user = userEvent.setup();
  const chat = deepApprovalChat();
  show(chat, {
    kind: "open",
    chatId: chat.chat.id,
    retention: "active",
    subAgent: "review-5",
  });
  resize(document.querySelector(".plan-workspace")!, 240);
  await ask(chat.chat.title);
  const heading = await screen.findByRole("heading", {
    name: "Check edge-case clock skew",
  });
  resize(heading.closest(".chat-layout")!, 240);
  expect(screen.queryByRole("button", { name: "Close Chat" })).toBeNull();
  expect(
    screen.queryByRole("button", { name: /^Sub-agent details/ }),
  ).toBeNull();

  await user.click(screen.getByRole("button", { name: "Chat actions" }));
  const menu = await screen.findByRole("menu", { name: "Chat actions" });
  await user.click(within(menu).getByRole("menuitem", { name: "Close Chat" }));

  await waitFor(() => expect(heading.isConnected).toBe(false));
  const row = screen.getByRole("button", {
    name: new RegExp(`^${chat.chat.title}`),
  });
  expect(document.activeElement).toBe(row);
});

test("opening a text preview from the Chat details drawer puts keyboard focus in the preview", async () => {
  const user = userEvent.setup();
  const chat = chatState({ id: "release", title: "Release notes" });
  const client = show(
    {
      chat,
      items: [
        {
          id: "sent-file",
          kind: "user",
          at: "2026-12-04T12:00:00Z",
          text: "Read these notes",
          delivery: "delivered",
          attachments: [
            { id: "notes", name: "notes.txt", media_type: "text/plain" },
          ],
        },
      ],
    },
    { kind: "open", chatId: chat.id, retention: "active" },
  );
  vi.spyOn(client, "attachmentPreview").mockResolvedValue({
    kind: "text",
    text: "Notes from the team",
  });
  resize(document.querySelector(".plan-workspace")!, 460);
  await ask(chat.title);
  await screen.findByRole("heading", { name: chat.title });
  resize(document.querySelector(".chat-layout")!, 460);

  const sentFile = await screen.findByRole("button", { name: "notes.txt" });
  await user.click(sentFile);
  const firstPanel = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  await within(firstPanel).findByText("Notes from the team");
  await user.click(screen.getByRole("button", { name: /^Tabs/ }));
  expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();

  const toggle = screen.getByRole("button", { name: "Details" });
  await user.click(toggle);
  const drawer = await screen.findByRole("dialog", { name: "Details" });
  await user.click(within(drawer).getByRole("button", { name: "notes.txt" }));
  const tabsPanel = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  expect(tabsPanel.isConnected).toBe(true);
  await waitFor(() =>
    expect(document.activeElement).toBe(
      within(tabsPanel).getByRole("region", { name: "notes.txt" }),
    ),
  );
  await user.keyboard("/");
  expect(
    within(tabsPanel).getByRole("textbox", { name: "Find in the text" }),
  ).toBeTruthy();
  await user.keyboard("{Escape}");
  expect(
    within(tabsPanel).queryByRole("textbox", {
      name: "Find in the text",
    }),
  ).toBeNull();
  expect(screen.getByRole("complementary", { name: "Tabs" })).toBeTruthy();
  await user.click(toggle);
  expect(await screen.findByRole("dialog", { name: "Details" })).toBeTruthy();
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("dialog", { name: "Details" })).toBeNull();
  await waitFor(() => expect(document.activeElement).toBe(toggle));
});

test("a simple Chat has only the lower dock and a manual collapse overrides new sub-agents", async () => {
  const base = deepApprovalChat();
  const chat: MockChat = {
    chat: { ...base.chat, activity: "idle", sub_agents: [] },
    items: [],
  };
  const client = show(chat, {
    kind: "open",
    chatId: chat.chat.id,
    retention: "active",
  });
  await ask(chat.chat.title);
  await screen.findByRole("heading", { name: chat.chat.title });
  resize(document.querySelector(".chat-layout")!, 1400);
  expect(
    screen.queryByRole("complementary", { name: "Chat details" }),
  ).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: "Details" }));
  const sidebar = within(
    await screen.findByRole("complementary", { name: "Chat details" }),
  );
  expect(sidebar.getByRole("region", { name: "Activity" })).toBeTruthy();
  expect(sidebar.getByRole("button", { name: "Context" })).toBeTruthy();
  expect(sidebar.queryByRole("button", { name: /Files|Plan/ })).toBeNull();

  const at = new Date().toISOString();
  act(() =>
    client.push(chat.chat.id, {
      id: "file-change",
      kind: "files",
      turn_id: "first-turn",
      state: "ended",
      at,
      files: [
        {
          path: "limiter.ts",
          open_path: "limiter.ts",
          kind: "modified",
          confirmed: true,
        },
      ],
    }),
  );
  expect(await sidebar.findByRole("button", { name: "Files" })).toBeTruthy();
  vi.spyOn(client, "turnChanges").mockResolvedValue({
    files: [
      {
        path: "limiter.ts",
        paths: ["limiter.ts"],
        from: null,
        incomplete: false,
        diffs: [],
      },
    ],
    incomplete: false,
    commands: [],
  });
  fireEvent.click(sidebar.getByRole("button", { name: /^Open limiter.ts/i }));
  const panel = within(
    await screen.findByRole("complementary", { name: "Tabs" }),
  );
  expect(
    panel.getByRole("tab", { name: "Turn Changes", selected: true }),
  ).toBeTruthy();
  expect(
    await panel.findByRole("heading", { name: "limiter.ts" }),
  ).toBeTruthy();
  expect(client.openedFiles).toEqual([]);

  fireEvent.click(screen.getByRole("button", { name: /^Tabs/ }));
  expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
  fireEvent.click(
    screen.getByRole("button", { name: /^Details/, pressed: true }),
  );
  act(() => client.patch(chat.chat.id, { sub_agents: base.chat.sub_agents }));
  expect(await screen.findByRole("button", { name: /^Details/ })).toBeTruthy();
  expect(
    screen.queryByRole("complementary", { name: "Chat details" }),
  ).toBeNull();
});

test("Files & Attachments includes the distinct Workspace files linked in transcript Markdown", async () => {
  const base = deepApprovalChat();
  const uri = (id: string) => `ticketd://attachment/workspace/${id}`;
  const at = new Date().toISOString();
  const chat: MockChat = {
    chat: { ...base.chat, activity: "idle", sub_agents: [] },
    items: [
      {
        id: "files-reply",
        kind: "response",
        turn_id: "first-turn",
        state: "complete",
        at,
        text: [
          `[Proposal.html](${uri("proposal")})`,
          "[Results.pdf][results]",
          `![Diagram.png](${uri("diagram")})`,
          `See [Raw files.zip](${uri("bundle")}) and [the proposal](${uri("proposal")}).`,
          "```md",
          `[Example.pdf](${uri("example")})`,
          "```",
          `[results]: ${uri("results")}`,
        ].join("\n\n"),
      },
      {
        id: "files-thinking",
        kind: "reasoning",
        state: "done",
        turn_id: "first-turn",
        at,
        text: "![Sketch](art/sketch.png)\n\n![Outside](../outside.png)",
      },
    ],
  };
  const client = show(chat, {
    kind: "open",
    chatId: chat.chat.id,
    retention: "active",
  });
  const readImage = vi
    .spyOn(client, "readLocalImage")
    .mockResolvedValue("data:image/png;base64,AAAA");
  await ask(chat.chat.title);
  resize(document.querySelector(".chat-layout")!, 1400);
  fireEvent.click(await screen.findByRole("button", { name: "Details" }));
  const sidebar = within(
    await screen.findByRole("complementary", { name: "Chat details" }),
  );
  expect(sidebar.getByRole("button", { name: "Files" })).toHaveProperty(
    "ariaExpanded",
    "true",
  );
  expect(
    sidebar.getAllByRole("listitem").map((row) => row.textContent?.trim()),
  ).toEqual([
    "Proposal.html",
    "Results.pdf",
    "Diagram.png",
    "Raw files.zip",
    "Sketch",
  ]);
  expect(readImage).not.toHaveBeenCalled();
  fireEvent.click(sidebar.getByRole("button", { name: "Proposal.html" }));
  const panel = within(
    await screen.findByRole("complementary", { name: "Tabs" }),
  );
  expect(
    panel.getByRole("tab", { name: "Proposal.html", selected: true }),
  ).toBeTruthy();
  expect(panel.getByRole("region", { name: "Proposal.html" })).toBeTruthy();
  const restoredSidebar = within(
    await screen.findByRole("complementary", { name: "Chat details" }),
  );
  fireEvent.click(restoredSidebar.getByRole("button", { name: "Sketch" }));
  const sketchPanel = within(
    await screen.findByRole("complementary", { name: "Tabs" }),
  );
  expect(
    sketchPanel.getByRole("tab", { name: "Sketch", selected: true }),
  ).toBeTruthy();
  await waitFor(() =>
    expect(readImage).toHaveBeenCalledExactlyOnceWith(
      chat.chat.id,
      "art/sketch.png",
    ),
  );
});

test("returning from a child with Chat details hidden focuses the Main Chat heading", async () => {
  const chat = deepApprovalChat();
  show(chat, { kind: "open", chatId: chat.chat.id, retention: "active" });
  await ask(chat.chat.title);
  const detailsToggle = await screen.findByRole("button", { name: /^Details/ });
  if (detailsToggle.getAttribute("aria-pressed") !== "true") {
    fireEvent.click(detailsToggle);
  }
  const sidebar = within(
    await screen.findByRole("complementary", { name: "Chat details" }),
  );
  fireEvent.click(
    sidebar.getByRole("button", { name: /^Check edge-case clock skew/ }),
  );
  await screen.findByRole("heading", { name: "Check edge-case clock skew" });
  fireEvent.click(
    screen.getByRole("button", { name: /^Details/, pressed: true }),
  );
  fireEvent.click(
    screen.getByRole("button", { name: `Back to ${chat.chat.title}` }),
  );
  expect(document.activeElement).toBe(
    await screen.findByRole("heading", { name: chat.chat.title }),
  );
});

test("file tabs persist across agents and Chats, and Escape returns focus before leaving the agent", async () => {
  const user = userEvent.setup();
  const chat = subAgentFixtures().running;
  const other = {
    ...subAgentFixtures().running,
    chat: {
      ...chat.chat,
      id: "other-chat",
      title: "Other conversation",
      sub_agents: [],
    },
    items: [],
  };
  (chat.items ??= []).push({
    kind: "user",
    id: "sent-child-file",
    at: "",
    owner: "sa-tests",
    text: "Child transcript",
    delivery: "delivered",
    attachments: [
      { id: "child-file", name: "Child notes.txt", media_type: "text/plain" },
    ],
  });
  const client = createMockChatClient({ chats: [chat, other] });
  vi.spyOn(client, "attachmentPreview").mockResolvedValue({
    kind: "text",
    text: "Previewed child notes",
  });
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <Asker
          request={{
            kind: "open",
            chatId: chat.chat.id,
            retention: "active",
            subAgent: "sa-tests",
          }}
        />
        <TestReads>
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );
  await ask(chat.chat.title);
  resize(document.querySelector(".chat-layout")!, 1400);
  const heading = await screen.findByRole("heading", {
    name: "Check limiter test coverage",
  });
  const pane = within(heading.closest("section")!);
  expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
  const source = pane.getByRole("button", { name: "Child notes.txt" });
  await user.click(source);
  const panel = within(
    await screen.findByRole("complementary", { name: "Tabs" }),
  );
  expect(
    panel.getByRole("tab", { name: "Child notes.txt", selected: true }),
  ).toBeTruthy();
  expect(client.attachmentPreview).toHaveBeenCalledWith(
    chat.chat.id,
    "child-file",
  );
  await panel.findByText("Previewed child notes");
  await waitFor(() =>
    expect(document.activeElement).toBe(
      panel.getByRole("region", { name: "Child notes.txt" }),
    ),
  );
  await user.keyboard("/");
  expect(panel.getByRole("textbox", { name: "Find in the text" })).toBeTruthy();
  await user.keyboard("{Escape}");
  expect(panel.queryByRole("textbox", { name: "Find in the text" })).toBeNull();
  expect(
    panel.getByRole("tab", { name: "Child notes.txt", selected: true }),
  ).toBeTruthy();
  await user.click(panel.getByRole("button", { name: "Expand Tabs" }));
  await user.keyboard("{Escape}");
  expect(screen.getByRole("complementary", { name: "Tabs" })).toBeTruthy();
  await user.keyboard("{Escape}");
  expect(
    await screen.findByRole("heading", { name: chat.chat.title }),
  ).toBeTruthy();
  // Re-open child and its attachment, then switch Chats to verify per-Chat tabs and panel state persist.
  await user.click(await screen.findByRole("button", { name: /^Details/ }));
  await user.click(
    within(
      screen.getByRole("complementary", { name: "Chat details" }),
    ).getByRole("button", { name: /^Check limiter test coverage/ }),
  );
  await screen.findByRole("heading", { name: "Check limiter test coverage" });
  const childPane = screen.getByRole("region", {
    name: "Check limiter test coverage",
  });
  await user.click(
    within(childPane).getByRole("button", { name: "Child notes.txt" }),
  );
  expect(
    await screen.findByRole("complementary", { name: "Tabs" }),
  ).toBeTruthy();
  await user.click(screen.getByRole("button", { name: /^Other conversation/ }));
  await screen.findByRole("heading", { name: "Other conversation" });
  expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
  await user.click(
    screen.getByRole("button", { name: new RegExp(`^${chat.chat.title}`) }),
  );
  const restoredPanel = within(
    await screen.findByRole("complementary", { name: "Tabs" }),
  );
  expect(
    restoredPanel.getByRole("region", { name: "Child notes.txt" }),
  ).toBeTruthy();
  await user.click(screen.getByRole("button", { name: /^Tabs/ }));
  expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
});

test("Sub-agent header shows Chat breadcrumb path and Sub-agent pill without L2 depth button", async () => {
  const chat = subAgentFixtures().running;
  const l1 = chat.chat.sub_agents.find((agent) => agent.id === "sa-tests")!;
  const l2 = {
    ...l1,
    id: "sa-l2",
    parent: l1.id,
    title: "Inspect lock contention",
    type: "Reviewer",
    model: "Claude Sonnet 4.5",
    status: "running" as const,
    ended_at: null,
    capabilities: { ...l1.capabilities, model: true, stop: true },
  };
  chat.chat.sub_agents = [...chat.chat.sub_agents, l2];
  chat.chat.folder = {
    ...chat.chat.folder,
    path: "/work/ticketd",
    name: "ticketd",
    missing: false,
  };

  show(chat, {
    kind: "open",
    chatId: chat.chat.id,
    retention: "active",
    subAgent: l2.id,
  });
  await ask(chat.chat.title);

  const heading = await screen.findByRole("heading", {
    name: "Inspect lock contention",
  });
  const pane = heading.closest("section") as HTMLElement;
  const header = pane.querySelector(".detail-header") as HTMLElement;
  expect(header).not.toBeNull();

  const nav = within(header).getByRole("navigation", {
    name: "Conversation path",
  });
  expect(nav.className).toContain("chat-crumb-path");
  expect(nav.querySelectorAll('[data-slot="return-crumb"]')).toHaveLength(2);
  expect(
    within(nav).getByRole("button", { name: `Back to ${chat.chat.title}` }),
  ).toBeTruthy();
  expect(
    within(nav).getByRole("button", { name: `Back to ${l1.title}` }),
  ).toBeTruthy();
  expect(within(nav).getByText("Sub-agent")).toBeTruthy();
  expect(heading.className).toContain("chat-head-title");

  expect(
    within(header).queryByRole("button", { name: /Sub-agent details/ }),
  ).toBeNull();
  expect(header.querySelector("[data-subagent-level]")).toBeNull();

  fireEvent.click(
    within(nav).getByRole("button", { name: `Back to ${l1.title}` }),
  );
  expect(await screen.findByRole("heading", { name: l1.title })).toBeTruthy();
});

test("Sub-agent page removes header ticket chips while Details keeps its linked Tickets navigable", async () => {
  const user = userEvent.setup();
  const chat = subAgentFixtures().running;
  const l1 = chat.chat.sub_agents.find((agent) => agent.id === "sa-tests")!;
  const destination = document.createElement("h2");
  destination.tabIndex = -1;
  document.body.appendChild(destination);
  const onBeside = vi.fn(() => {
    destination.focus();
  });
  chat.chat.sub_agents = chat.chat.sub_agents.map((agent) =>
    agent.id === l1.id
      ? {
          ...agent,
          linked_tickets: [
            {
              id: "t-kq29",
              reference: "T-KQ29",
              title: "Rate limit the public API",
              status: "In progress",
              trashed: false,
            },
          ],
        }
      : agent,
  );
  const client = createMockChatClient({ chats: [chat] });
  try {
    render(
      <ChatClientContext value={client}>
        <ChatProvider>
          <Asker
            request={{
              kind: "open",
              chatId: chat.chat.id,
              retention: "active",
              subAgent: l1.id,
            }}
          />
          <TestReads>
            <ChatsView beside={null} onBeside={onBeside} />
          </TestReads>
        </ChatProvider>
      </ChatClientContext>,
    );
    await ask(chat.chat.title);
    await screen.findByRole("heading", { name: l1.title });

    expect(
      screen.queryByRole("button", { name: /^Sub-agent details/ }),
    ).toBeNull();
    expect(screen.queryByRole("group", { name: "Linked tickets" })).toBeNull();

    const detailsToggle = screen.getByRole("button", { name: /^Details/ });
    if (detailsToggle.getAttribute("aria-pressed") !== "true") {
      await user.click(detailsToggle);
    }
    const details = await screen.findByRole("complementary", {
      name: "Chat details",
    });
    const linked = within(details).getByRole("region", { name: "Tickets" });
    await user.click(
      within(linked).getByRole("button", {
        name: "Open T-KQ29 Rate limit the public API",
      }),
    );

    expect(onBeside).toHaveBeenCalledWith("T-KQ29", "open", chat.chat.id);
    expect(document.activeElement).toBe(destination);
  } finally {
    destination.remove();
  }
});

test("Chat Details shows a regular-weight heading, file changes, plan progress, and context", async () => {
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText },
  });
  const base = deepApprovalChat();
  const at = "2026-12-08T12:00:00Z";
  const chat: MockChat = {
    chat: {
      ...base.chat,
      activity: "idle",
      sub_agents: [],
      folder: {
        path: "/work/ticketd-wt",
        name: "ticketd-wt",
        managed: false,
        missing: false,
        shared_with: [],
        branch: { kind: "detached", name: "chat-7277" },
        project: null,
      },
      context: {
        used: 69_000,
        window: 1_000_000,
        categories: [{ name: "Messages", tokens: 69_000 }],
        at: Date.now(),
      },
      links: [
        {
          kind: "ticket",
          id: "t-ub692",
          reference: "T-UB692",
          title: "Stop dev build from rebuilding",
          status: "In progress",
        },
      ],
      workflow_guide: {
        document_id: "doc-agents",
        title: "AGENTS.md",
        changed: false,
        available: true,
      },
    },
    items: [
      {
        id: "files-1",
        kind: "files",
        turn_id: "t1",
        state: "ended",
        at,
        files: [
          {
            path: "src/storage.rs",
            open_path: "src/storage.rs",
            kind: "modified",
            confirmed: true,
            added_lines: 42,
            removed_lines: 8,
          },
          {
            path: "~/Downloads/source.csv",
            open_path: "/home/reviewer/Downloads/source.csv",
            kind: "modified",
            confirmed: true,
          },
        ],
      },
      {
        id: "screenshots",
        kind: "steps",
        turn_id: "t1",
        at,
        steps: [
          {
            kind: "other",
            target: "Checkout screenshots",
            state: "done",
            pictures: [1, 2].map((index) => ({
              id: `00000000-0000-4000-8000-00000000000${index}`,
              kind: "screenshot",
              width: 320,
              height: 200,
            })),
          },
        ],
      },
      {
        id: "plan-1",
        kind: "plan",
        turn_id: "t1",
        state: "running",
        at,
        steps: [
          { text: "Audit rail", status: "completed" },
          { text: "Wire inspector", status: "in_progress" },
          { text: "Run tests", status: "pending" },
        ],
      },
    ],
  };

  show(chat, { kind: "open", chatId: chat.chat.id, retention: "active" });
  await ask(chat.chat.title);
  resize(document.querySelector(".chat-layout")!, 1400);
  fireEvent.click(await screen.findByRole("button", { name: "Details" }));
  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  const heading = within(rail).getByRole("heading", { name: "Details" });
  expect(heading.classList.contains("font-normal")).toBe(true);
  expect(rail.querySelector(".rail-scroll")).toBeTruthy();

  const filesSection = within(rail).getByRole("region", { name: "Files" });
  const filesToggle = within(filesSection).getByRole("button", {
    name: "Files",
  });
  expect(filesToggle.getAttribute("aria-expanded")).toBe("true");
  expect(within(filesToggle).getByText("2")).toBeTruthy();
  expect(
    within(filesSection).getByRole("button", { name: "Screenshots, 2" }),
  ).toBeTruthy();
  expect(within(filesSection).getByText("Downloads")).toBeTruthy();
  expect(filesSection.querySelector(".rail-diff-add")?.textContent).toBe("+42");
  expect(filesSection.querySelector(".rail-diff-del")?.textContent).toBe(
    "\u22128",
  );

  const planSection = within(rail).getByRole("region", { name: "Plan" });
  const planToggle = within(planSection).getByRole("button", { name: "Plan" });
  // Design v4: open, with the bar and only the step in hand.
  expect(planToggle.getAttribute("aria-expanded")).toBe("true");
  expect(within(planSection).getByText("1 of 3")).toBeTruthy();
  expect(planSection.querySelector(".plan-split-bar")).toBeTruthy();
  expect(within(planSection).getByText("Wire inspector")).toBeTruthy();
  expect(within(planSection).queryByText("Audit rail")).toBeNull();
  fireEvent.click(planToggle);
  expect(within(planSection).queryByText("Wire inspector")).toBeNull();

  const contextSection = within(rail).getByRole("region", { name: "Context" });
  const contextToggle = within(contextSection).getByRole("button", {
    name: "Context",
  });
  expect(contextToggle.getAttribute("aria-expanded")).toBe("true");
  expect(within(contextSection).getByText("69k / 1M")).toBeTruthy();
  const folderRow = within(contextSection).getByRole("button", {
    name: /ticketd-wt.*Local/,
  });
  fireEvent.click(folderRow);
  expect(writeText).toHaveBeenCalledWith("/work/ticketd-wt");
  expect(
    within(contextSection).getByText("chat-7277").closest("[data-static]")
      ?.textContent,
  ).toContain("Detached");
  expect(
    within(contextSection).getByRole("button", { name: /Open T-UB692/ }),
  ).toBeTruthy();
  expect(
    within(contextSection).getByRole("button", {
      name: /Instructions.*AGENTS\.md/,
    }),
  ).toBeTruthy();
});

test("Escape on document.body returns from a sub-agent page to the main Chat (WebKit)", async () => {
  const chat = deepApprovalChat();
  show(chat, {
    kind: "open",
    chatId: chat.chat.id,
    retention: "active",
    subAgent: "review-2",
  });
  await ask(chat.chat.title);
  await screen.findByRole("heading", { name: "Verify Retry-After headers" });

  // Open the wide Details rail (not a dialog) so focus mimics WebKit button click on body.
  fireEvent.click(await screen.findByRole("button", { name: /^Details/ }));
  await screen.findByRole("complementary", { name: "Chat details" });
  (document.activeElement as HTMLElement | null)?.blur?.();
  expect(document.activeElement).toBe(document.body);

  fireEvent.keyDown(document.body, { key: "Escape" });
  await screen.findByRole("heading", { name: chat.chat.title });
});
