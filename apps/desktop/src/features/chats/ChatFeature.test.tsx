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
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, expect, test, vi } from "vitest";
import { App } from "@/app/App";
import { ChatClientContext } from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatsView } from "@/features/chats/ChatsView";
import { LinkPicker } from "@/features/chats/LinkPicker";
import {
  chatState,
  createMockChatClient,
  type MockChatClient,
} from "@/features/chats/mock-client";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault, unknownCommands } from "@/test/bridge-defaults";
import { selectAutomationView } from "@/test/automation-navigation";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (command: string, args: never) =>
    command === "workspace_change_token"
      ? 1
      : command === "find_tickets_with_updates"
        ? []
        : bridgeDefault(command, args),
}));
vi.mock("@/features/tickets/DependencyGraph", () => ({ default: () => null }));
Element.prototype.scrollIntoView = () => {};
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
Object.defineProperty(window, "matchMedia", {
  value: () => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  }),
});

afterEach(() => {
  cleanup();
  localStorage.clear();
  resizeListeners.clear();
  expect(unknownCommands).toEqual([]);
});

test("the Chat Link picker offers no archived Project and tells how to reactivate it", async () => {
  const client = createMockChatClient({
    records: [
      { kind: "project", id: "old", title: "Obsolete repo", archived: true },
    ],
  });
  const onPick = vi.fn();
  render(
    <ChatClientContext value={client}>
      <LinkPicker linked={[]} onPick={onPick} />
    </ChatClientContext>,
  );
  fireEvent.click(screen.getByRole("button", { name: "Link a record" }));
  const search = await screen.findByRole("combobox");
  fireEvent.change(search, { target: { value: "obsolete" } });
  expect(
    await screen.findByText(
      "Obsolete repo is archived. Reactivate it on the Projects page to link it.",
    ),
  ).toBeTruthy();
  expect(screen.queryByRole("option")).toBeNull();
  fireEvent.keyDown(search, { key: "Enter" });
  expect(onPick).not.toHaveBeenCalled();
});

const waitingChat = () => ({
  chat: chatState({ id: "c1", title: "Limiter", activity: "waiting" }),
  items: [
    {
      id: "req-1",
      at: "2026-11-10T10:00:00Z",
      kind: "request" as const,
      request: "approval" as const,
      title: "Codex wants to run",
      subject: "npm test",
      options: [{ id: "once", label: "Allow once" }],
      free_text: false,
      state: "pending" as const,
    },
  ],
});
const settings = (client: MockChatClient) =>
  render(
    <ChatClientContext value={client}>
      <ChatProvider>{null}</ChatProvider>
    </ChatClientContext>,
  );
test("Quit names the runs it would stop", async () => {
  const client = createMockChatClient();
  client.runsGoing = 1;
  settings(client);
  act(() => client.requestQuit());
  const dialog = await screen.findByRole("dialog", { name: "Quit ticketd?" });
  expect(dialog.getAttribute("data-size")).toBe("sm");
  expect(dialog.textContent).toContain(
    "1 run is still working. Quitting stops it. Closing the window instead keeps it running.",
  );
  expect(client.quit).toBe(false);
});

test("working Chats show a spinner in each row until work stops", async () => {
  const client = createMockChatClient({
    chats: [
      { chat: chatState({ id: "c1", title: "Limiter", activity: "working" }) },
      {
        chat: chatState({
          id: "c2",
          title: "Billing",
          activity: "working",
          unseen: true,
        }),
      },
    ],
  });
  app(client);
  const entry = await screen.findByRole("button", { name: "Chats, 2 working" });
  expect(entry.querySelector(".sidebar-working")).not.toBeNull();
  fireEvent.click(entry);
  const list = within(await screen.findByRole("list", { name: "Chats" }));
  const limiter = await list.findByRole("button", { name: /^Limiter/ });
  const billing = await list.findByRole("button", { name: /^Billing.*unread/ });
  for (const row of [limiter, billing]) {
    expect(within(row).getByText("Working")).toBeTruthy();
    expect(row.querySelector(".chat-spin")?.getAttribute("aria-hidden")).toBe(
      "true",
    );
  }
  expect(billing.querySelector('[data-slot="status-dot"]')).not.toBeNull();

  await act(() => client.stop("c1"));
  const stopped = await list.findByRole("button", {
    name: /^Limiter.*You stopped it/,
  });
  expect(stopped.querySelector(".chat-spin")).toBeNull();
});

test("Quit asks before stopping working Chats; Cancel leaves them running", async () => {
  const client = createMockChatClient({ chats: [waitingChat()] });
  settings(client);
  act(() => client.requestQuit());
  let dialog = await screen.findByRole("dialog", { name: "Quit ticketd?" });
  expect(dialog.textContent).toContain(
    "1 Chat is still working. Quitting stops it. Closing the window instead keeps it running.",
  );
  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  expect(client.quit).toBe(false);
  expect((await client.openChat("c1")).chat.activity).toBe("waiting");

  act(() => client.requestQuit());
  dialog = await screen.findByRole("dialog", { name: "Quit ticketd?" });
  fireEvent.click(within(dialog).getByRole("button", { name: "Quit" }));
  await waitFor(() => expect(client.quit).toBe(true));
});

test("Quit goes straight through when no Chat is working", async () => {
  const client = createMockChatClient();
  settings(client);
  act(() => client.requestQuit());
  await waitFor(() => expect(client.quit).toBe(true));
  expect(screen.queryByRole("dialog")).toBeNull();
});

const app = (client: MockChatClient) =>
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );

test("Chats and Automations are available with a saved experimental opt-out", async () => {
  localStorage.setItem("ticketd.preferences", JSON.stringify({ chat: false }));
  app(createMockChatClient());
  await screen.findByRole("button", { name: "Chats" });
  const entry = await screen.findByRole("button", { name: "Automations" });
  fireEvent.click(entry);
  expect(entry.getAttribute("aria-current")).toBe("page");
  expect(
    await screen.findByRole("region", { name: "Automation list" }),
  ).toBeTruthy();
  await selectAutomationView("Agents");
  expect(await screen.findByRole("list", { name: "Agents" })).toBeTruthy();
});

test("a waiting Chat counts in the Inbox, and the Chats entry opens the list", async () => {
  const client = createMockChatClient({ chats: [waitingChat()] });
  app(client);
  const inbox = await screen.findByRole("button", {
    name: "Inbox, 1 needs you",
  });
  // The Chats entry counts what runs, never what waits: nothing is counted twice.
  const entry = screen.getByRole("button", { name: "Chats" });
  fireEvent.click(entry);
  expect(entry.getAttribute("aria-current")).toBe("page");
  expect(await screen.findByRole("list", { name: "Chats" })).toBeTruthy();

  // Answered elsewhere: the indicator follows the host, not the workspace poll.
  await act(() => client.stop("c1"));
  await waitFor(() => expect(inbox.getAttribute("aria-label")).toBe("Inbox"));

  fireEvent.click(screen.getByRole("button", { name: "Search or jump to…" }));
  fireEvent.click(await screen.findByRole("option", { name: "New Chat" }));
  expect(
    await screen.findByRole("heading", { name: "What should we work on?" }),
  ).toBeTruthy();
});

test("a clicked notification opens its Chat on the first visit to Chats", async () => {
  const client = createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Limiter" }), items: [] }],
  });
  app(client);
  await screen.findByRole("button", { name: "Chats" });
  act(() => client.requestOpen({ chat_id: "c1", retention: "active" }));
  expect(await screen.findByRole("heading", { name: "Limiter" })).toBeTruthy();
});

test("S2: desktop Chat moves LinkedRecords into right-anchored .header-context-ghost popover", async () => {
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "c1",
          title: "Calmer header",
          folder: {
            name: "ticketd",
            path: "/work/ticketd",
            branch: { kind: "branch", name: "feat/calmer-chat" },
          },
          links: [
            {
              kind: "ticket",
              id: "t1",
              reference: "T-UB692",
              title: "Stop dev build from migrating live workspace",
              status: "In progress",
            },
            {
              kind: "ticket",
              id: "t2",
              reference: "T-UB697",
              title: "Audit CSS tokens",
              status: "In review",
            },
          ],
        }),
        items: [],
      },
    ],
  });
  const removeLink = vi.spyOn(client, "removeLink");
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );

  fireEvent.click(
    await screen.findByRole("button", { name: /^Calmer header/ }),
  );
  const heading = await screen.findByRole("heading", { name: "Calmer header" });
  const pane = heading.closest("section") as HTMLElement;
  const layout = pane.closest(".chat-layout") as HTMLElement;
  resize(layout, 1280);
  const header = pane.querySelector(".detail-header") as HTMLElement;
  const actions = header.querySelector(".detail-actions") as HTMLElement;

  // Desktop (> 560px) omits the pinned LinkedRecords bar and branch/context trigger in the header.
  expect(pane.querySelector(".chat-linked")).toBeNull();
  expect(header.querySelector("[data-header-context]")).toBeNull();
  expect(
    within(actions).queryByRole("button", { name: "Find in Chat" }),
  ).toBeNull();

  fireEvent.click(within(actions).getByRole("button", { name: /^Details/ }));
  const details = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  const contextRegion = within(details).getByRole("region", {
    name: "Context",
  });
  expect(contextRegion.textContent).toContain("feat/calmer-chat");
  const linked = within(details).getByRole("group", { name: "Linked records" });
  expect(
    within(linked).getByRole("button", {
      name: "Open T-UB692 Stop dev build from migrating live workspace",
    }),
  ).toBeTruthy();
  const t2Row = within(linked).getByRole("button", {
    name: "Open T-UB697 Audit CSS tokens",
  });
  fireEvent.contextMenu(t2Row);
  fireEvent.click(await screen.findByRole("menuitem", { name: "Remove link" }));
  expect(removeLink).toHaveBeenCalledWith("c1", { kind: "ticket", id: "t2" });
});

test("T-UB711: LinkedRecords compact strip renders only when pane width <= 560px and hides on desktop", async () => {
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "c1",
          title: "Narrow links",
          links: [
            {
              kind: "ticket",
              id: "t1",
              reference: "T-UB692",
              title:
                "Very long ticket title that should truncate without colliding",
              status: "In progress",
            },
            {
              kind: "ticket",
              id: "t2",
              reference: "T-UB697",
              title: "Second linked ticket",
              status: "In review",
            },
          ],
        }),
        items: [],
      },
    ],
  });
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );

  fireEvent.click(await screen.findByRole("button", { name: /^Narrow links/ }));
  const heading = await screen.findByRole("heading", { name: "Narrow links" });
  const pane = heading.closest("section") as HTMLElement;
  const layout = pane.closest(".chat-layout") as HTMLElement;
  expect(pane.querySelector(".chat-linked")).toBeNull();

  resize(layout, 480);
  const strip = within(pane).getByRole("group", { name: "Linked records" });
  expect(
    within(strip).getByRole("button", { name: /Open T-UB692/ }),
  ).toBeTruthy();
  expect(pane.querySelector("[data-header-context]")).toBeNull();
  fireEvent.click(
    within(strip).getByRole("button", { name: "1 more linked record" }),
  );
  const popover = await screen.findByRole("dialog", { name: "Chat context" });
  expect(
    within(popover).getByRole("region", { name: "Folder" }).textContent,
  ).toContain("web-app");
  const linked = within(popover).getByRole("group", { name: "Linked records" });
  expect(
    within(linked).getByRole("button", { name: /Open T-UB697/ }),
  ).toBeTruthy();
  fireEvent.keyDown(popover, { key: "Escape" });

  resize(layout, 740);
  expect(pane.querySelector(".chat-linked")).toBeNull();
  expect(pane.querySelector("[data-header-context]")).toBeNull();
  fireEvent.click(within(pane).getByRole("button", { name: /^Details/ }));
  const details = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  expect(
    within(details).getByRole("button", {
      name: /Open T-UB692/,
    }),
  ).toBeTruthy();
});

test("Details > Context uses Layers icon for a linked Plan", async () => {
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "c-plan",
          title: "Plan Chat",
          links: [{ kind: "plan", id: "plan-1", title: "Release Q1" }],
        }),
        items: [],
      },
    ],
  });
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );

  fireEvent.click(await screen.findByRole("button", { name: /^Plan Chat/ }));
  const heading = await screen.findByRole("heading", { name: "Plan Chat" });
  const layout = heading.closest(".chat-layout") as HTMLElement;
  resize(layout, 1280);
  fireEvent.click(screen.getByRole("button", { name: /^Details/ }));
  const details = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  const planRow = within(details).getByRole("button", {
    name: "Open the Plan Release Q1",
  });
  expect(planRow.textContent).toContain("Release Q1");
  expect(planRow.querySelector("svg.lucide-layers")).not.toBeNull();
  expect(planRow.querySelector("svg.lucide-list-checks")).toBeNull();
});

test("Chat details toggle shows 6px corner attention dot when rail is hidden and attention is needed", async () => {
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "c1",
          title: "Needs attention",
          activity: "waiting",
        }),
        items: [],
      },
      {
        chat: chatState({
          id: "c-failed",
          title: "Failed turn",
          activity: "failed",
        }),
        items: [],
      },
      {
        chat: chatState({
          id: "c-interrupted",
          title: "Interrupted turn",
          activity: "interrupted",
        }),
        items: [],
      },
      {
        chat: chatState({
          id: "c-agent-failed",
          title: "Failed sub-agent",
          activity: "idle",
          sub_agents: [
            {
              id: "sa-1",
              title: "Check logs",
              status: "failed",
              started_at: "2026-11-10T10:00:00Z",
              ended_at: "2026-11-10T10:01:00Z",
              runs: 1,
              steps_count: 2,
              files_changed: 0,
              capabilities: {
                brief: true,
                text: true,
                reasoning: true,
                model: true,
                end: true,
                stop: false,
                resume: false,
                direct_message: false,
              },
            },
          ],
        }),
        items: [],
      },
    ],
  });
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );

  fireEvent.click(
    await screen.findByRole("button", { name: /^Needs attention/ }),
  );
  await screen.findByRole("heading", { name: "Needs attention" });

  const toggle = screen.getByRole("button", {
    name: "Details, needs attention",
  });
  expect(toggle.hasAttribute("data-details-toggle")).toBe(true);
  expect(toggle.getAttribute("data-size")).toBe("icon-compact");
  const dot = toggle.querySelector(
    '[data-slot="status-dot"][data-tone="attention"]',
  ) as HTMLElement | null;
  expect(dot).not.toBeNull();
  expect(dot?.style.width).toBe("6px");
  expect(dot?.style.height).toBe("6px");

  fireEvent.keyDown(document.body, { key: "Tab" });
  act(() => toggle.focus());
  expect((await screen.findByRole("tooltip")).textContent).toBe(
    "Details · Needs attention",
  );

  fireEvent.click(toggle);
  const header = (
    await screen.findByRole("heading", { name: "Needs attention" })
  )
    .closest("section")!
    .querySelector(".detail-header") as HTMLElement;
  const hideToggle = await within(header).findByRole("button", {
    name: "Details",
  });
  expect(hideToggle.getAttribute("aria-pressed")).toBe("true");
  expect(
    hideToggle.querySelector('[data-slot="status-dot"][data-tone="attention"]'),
  ).toBeNull();

  // Failed and interrupted Chats also surface attention on the hidden-rail toggle.
  for (const title of ["Failed turn", "Interrupted turn"]) {
    fireEvent.click(
      await screen.findByRole("button", { name: new RegExp(`^${title}`) }),
    );
    await screen.findByRole("heading", { name: title });
    const attentionToggle = screen.getByRole("button", {
      name: "Details, needs attention",
    });
    expect(
      attentionToggle.querySelector(
        '[data-slot="status-dot"][data-tone="attention"]',
      ),
    ).not.toBeNull();
  }

  // Sub-agent attention also shows the inline attention dot when Details is hidden.
  fireEvent.click(
    await screen.findByRole("button", { name: /^Failed sub-agent/ }),
  );
  await screen.findByRole("heading", { name: "Failed sub-agent" });
  const compactHeader = screen
    .getByRole("heading", { name: "Failed sub-agent" })
    .closest("section")!
    .querySelector(".detail-header") as HTMLElement;
  const openDetailsToggle = within(compactHeader).getByRole("button", {
    name: "Details",
  });
  if (openDetailsToggle.getAttribute("aria-pressed") === "true") {
    fireEvent.click(openDetailsToggle);
  }
  const compactToggle = within(compactHeader).getByRole("button", {
    name: /^Details, needs attention/,
  });
  expect(compactToggle.getAttribute("data-size")).toBe("icon-compact");
  expect(
    compactToggle.querySelector(
      '[data-slot="status-dot"][data-tone="attention"]',
    ),
  ).not.toBeNull();
});

test("chats CSS preserves StatusDot fills, native Button roles, 28px worktree chip, and shared corner dot scoping", () => {
  const rolesCss = readFileSync(
    join(__dirname, "../../components/ui/surface-roles/chats-chats.css"),
    "utf8",
  );
  const chatsCss = readFileSync(join(__dirname, "chats.css"), "utf8");

  expect(rolesCss).not.toMatch(
    /\[data-slot="status-dot"\]\[data-tone="attention"\]/,
  );
  expect(rolesCss).not.toMatch(/\.chat-pane \[data-header-context\]\s*\{/);
  expect(rolesCss).not.toContain("padding: 0 6px;");

  const detailsCss = readFileSync(
    join(__dirname, "../tabs/main-object-details.css"),
    "utf8",
  );
  // The corner dot on the icon-only Details and Tabs toggles is shared by every main object.
  expect(detailsCss).toContain(
    '[data-details-toggle] > [data-slot="status-dot"]',
  );
  expect(chatsCss).not.toMatch(
    /\[data-details-toggle\] > \[data-slot="status-dot"\]\[data-tone="attention"\]/,
  );
  expect(chatsCss).toMatch(/\.worktree-chip\s*\{[^}]*height:\s*28px/);
  expect(chatsCss).toMatch(
    /\.worktree-chip > svg\s*\{[^}]*width:\s*14px;\s*height:\s*14px;/,
  );
});

test("T-AX238: header Folder popover and Chat details Context rail render branch ahead and changed counts", async () => {
  localStorage.clear();
  const gitChat = chatState({
    id: "c-git-tele",
    title: "Git telemetry chat",
    folder: {
      path: "/repo/ticketd",
      missing: false,
      managed: false,
      branch: { kind: "branch", name: "chat-7277" },
    },
  });
  const plainChat = chatState({
    id: "c-plain-tele",
    title: "Plain folder chat",
    folder: {
      path: "/tmp/plain",
      missing: false,
      managed: false,
    },
  });
  const client = createMockChatClient({
    chats: [
      { chat: gitChat, items: [] },
      { chat: plainChat, items: [] },
    ],
    gitStatus: {
      "c-git-tele": {
        is_git_repo: true,
        branch: "chat-7277",
        detached: false,
        ahead: 2,
        behind: 1,
        dirty_count: 3,
        staged_count: 1,
        dirty_added: 0,
        dirty_removed: 0,
        pr_url: "https://github.com/org/repo/compare/chat-7277?expand=1",
      },
    },
  });

  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );

  fireEvent.click(
    await screen.findByRole("button", { name: /^Git telemetry chat/ }),
  );
  await screen.findByRole("heading", { name: "Git telemetry chat" });
  const workspace = document.querySelector(".plan-workspace");
  if (workspace) resize(workspace, 1500);
  const pane = screen
    .getByRole("heading", { name: "Git telemetry chat" })
    .closest("section") as HTMLElement;
  const layout = pane.closest(".chat-layout") as HTMLElement;
  resize(layout, 1280);
  const showDetailsBtn = within(pane).getByRole("button", {
    name: /^Details/,
  });
  if (showDetailsBtn.getAttribute("aria-pressed") !== "true") {
    fireEvent.click(showDetailsBtn);
  }

  const rail = await screen.findByRole(
    "complementary",
    { name: "Chat details" },
    { timeout: 1500 },
  );
  const contextSection = within(rail).getByRole("region", { name: "Context" });
  await waitFor(
    () => {
      expect(within(contextSection).getByText("↑2")).toBeTruthy();
      expect(within(contextSection).getByText("↓1")).toBeTruthy();
      // Design v4: the branch row shows only ahead/behind; Files lists the changes.
      expect(within(contextSection).queryByText("3 changed")).toBeNull();
    },
    { timeout: 1500 },
  );
  const statsContainer = contextSection.querySelector(".chat-git-branch-stats");
  expect(statsContainer).not.toBeNull();
  expect(pane.querySelector("[data-header-context]")).toBeNull();

  // Non-git folder omits Git ahead/changed badges cleanly.
  fireEvent.click(screen.getByRole("button", { name: /^Plain folder chat/ }));
  await screen.findByRole(
    "heading",
    { name: "Plain folder chat" },
    { timeout: 1500 },
  );
  const plainPane = screen
    .getByRole("heading", { name: "Plain folder chat" })
    .closest("section") as HTMLElement;
  const plainLayout = plainPane.closest(".chat-layout") as HTMLElement;
  resize(plainLayout, 1280);
  const plainToggle = within(plainPane).getByRole("button", {
    name: /^Details/,
  });
  if (plainToggle.getAttribute("aria-pressed") !== "true") {
    fireEvent.click(plainToggle);
  }
  const plainRail = await screen.findByRole(
    "complementary",
    { name: "Chat details" },
    { timeout: 1500 },
  );
  expect(within(plainRail).queryByText(/↑/)).toBeNull();
});
