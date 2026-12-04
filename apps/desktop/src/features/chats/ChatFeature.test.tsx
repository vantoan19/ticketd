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
import { afterEach, expect, test, vi } from "vitest";
import { App } from "@/app/App";
import { ChatClientContext } from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { LinkPicker } from "@/features/chats/LinkPicker";
import {
  chatState,
  createMockChatClient,
  type MockChatClient,
} from "@/features/chats/mock-client";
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
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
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
