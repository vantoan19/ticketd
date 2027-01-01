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

import { DraftRecoveryProvider } from "@/lib/draft-recovery";
import * as pullRequestApi from "@/lib/api/github-pull-request-attention";
import { reportWorkspaceFailure } from "@/lib/workspace-state";
import { setPreference } from "@/lib/preferences";
import {
  act,
  fireEvent,
  render,
  waitFor,
  screen,
  within,
} from "@testing-library/react";
import { expect, test } from "vitest";
import userEvent from "@testing-library/user-event";
import { App } from "@/app/App";
import { bridgeDefault } from "@/test/bridge-defaults";
import {
  bridge,
  bulkTicket,
  counted,
  dialogAnimationSignals,
  paletteTickets,
  renderBulk,
  setupAppTestLifecycle,
  viewportState,
  openFiles,
} from "./app-test-harness";

setupAppTestLifecycle();

test("command palette opens with navigation and returns focus on Escape", async () => {
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  const opener = await screen.findByRole("button", { name: "Artifacts" });
  opener.focus();
  fireEvent.keyDown(opener, { key: "k", ctrlKey: true });
  const input = await screen.findByRole(
    "combobox",
    {
      name: "Search tickets and destinations",
    },
    { timeout: 3000 },
  );
  expect(document.activeElement).toBe(input);
  expect(screen.getByRole("option", { name: /Inbox/ })).toBeTruthy();
  expect(
    screen
      .getByRole("option", { name: "New ticket" })
      .getAttribute("aria-description"),
  ).toBe("Shortcut C");
  expect(
    screen
      .getByRole("option", { name: "Settings" })
      .getAttribute("aria-description"),
  ).toBe("Shortcut G then S");
  await vi.waitFor(() =>
    expect(input.getAttribute("aria-activedescendant")).toBeTruthy(),
  );
  const firstActive = input.getAttribute("aria-activedescendant");
  fireEvent.keyDown(input, { key: "ArrowDown" });
  await vi.waitFor(() =>
    expect(input.getAttribute("aria-activedescendant")).not.toBe(firstActive),
  );
  expect(
    document
      .getElementById(input.getAttribute("aria-activedescendant") ?? "")
      ?.getAttribute("role"),
  ).toBe("option");
  fireEvent.keyDown(input, { key: "Escape" });
  await vi.waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  await vi.waitFor(() => expect(document.activeElement).toBe(opener));
});

test("New Chat from the command palette puts typing focus in the compact composer", async () => {
  viewportState.narrowViewport = true;
  bridge.invoke.mockImplementation(bridgeDefault);
  const user = userEvent.setup();
  render(<App />);
  await screen.findByRole("main");
  await user.keyboard("{Control>}k{/Control}");
  const search = await screen.findByRole("combobox", {
    name: "Search tickets and destinations",
  });
  await user.type(search, "New Chat");
  await screen.findByRole("option", { name: "New Chat" });
  await user.keyboard("{Enter}");
  const composer = await screen.findByRole("textbox", {
    name: "Describe a task or ask a question",
  });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  await waitFor(() => expect(document.activeElement).toBe(composer));
  await user.keyboard("Start here");
  expect((composer as HTMLTextAreaElement).value).toBe("Start here");
});

test("the command palette finds Files by name and by its former name", async () => {
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  const context = await screen.findByRole("navigation", { name: "Context" });
  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  const input = await screen.findByRole("combobox", {
    name: "Search tickets and destinations",
  });
  fireEvent.change(input, { target: { value: "files" } });
  expect(screen.getByRole("option", { name: "Files" })).toBeTruthy();
  fireEvent.change(input, { target: { value: "attachments" } });
  fireEvent.click(screen.getByRole("option", { name: "Files" }));
  expect(await screen.findByRole("region", { name: "Files" })).toBeTruthy();
  expect(
    within(context).getByRole("button", { name: "Files", current: "page" }),
  ).toBeTruthy();
});

test.each([
  ["i", "Inbox"],
  ["a", "All tickets"],
  ["r", "All tickets"],
  ["p", "All tickets"],
  ["t", "Today"],
  ["d", "Documents"],
])("G then %s navigates to %s", async (key, label) => {
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  await screen.findByRole("button", { name: "Artifacts" });
  fireEvent.keyDown(document.body, { key: "g" });
  fireEvent.keyDown(document.body, { key });
  await vi.waitFor(() =>
    expect(
      screen
        .getByRole("button", { name: new RegExp(`^${label}`) })
        .getAttribute("aria-current"),
    ).toBe("page"),
  );
  expect(screen.queryByRole("dialog")).toBeNull();
});

test.each(["fv1", "T-FV11", "Unloaded title"])(
  "palette searches globally for %s and opens the selected Ticket",
  async (query) => {
    const found = bulkTicket(1, {
      reference: "T-FV11",
      title: "Unloaded title",
    });
    bridge.invoke.mockImplementation(
      (
        command: string,
        args?: { query?: string; id?: string; reference?: string },
      ) => {
        if (command === "search_tickets") {
          expect(args?.query).toBe(query);
          return [found];
        }
        if (command === "show_ticket") return found;
        return bridgeDefault(command, args);
      },
    );
    render(<App />);
    await screen.findByRole("button", { name: "Artifacts" });
    fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
    const input = await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    });
    fireEvent.change(input, { target: { value: query } });
    const result = await screen.findByRole("option", { name: /T-FV11/ });
    expect(result.textContent).toContain("Unloaded title");
    expect(bridge.invoke).toHaveBeenCalledWith(
      "search_tickets",
      expect.objectContaining({ project: null, query }),
    );
    fireEvent.keyDown(input, { key: "Enter" });
    expect(
      await screen.findByRole("textbox", { name: "Title" }, { timeout: 3000 }),
    ).toBeTruthy();
    expect(screen.queryByRole("dialog")).toBeNull();
  },
);

test("palette results distinguish duplicate titles by reference, scope and matching passage", async () => {
  const title =
    "Confirm the retry produces one charge for every supported checkout configuration";
  const first = bulkTicket(1, {
    reference: "T-FV11",
    title,
    status: "In review",
    project_id: "billing",
    body: "A retry should preserve the payment receipt.",
  });
  const second = bulkTicket(2, {
    reference: "T-FV12",
    title,
    status: "Todo",
    body: "The payment export needs a separate check.",
  });
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "search_tickets") return [first, second];
    if (command === "list_projects")
      return [{ id: "billing", name: "Billing", path: "", paths: [] }];
    if (command === "search_documents")
      return [
        {
          id: "receipt",
          heading: title,
          origin_ticket: "T-FV11",
          snippet: "Compare the payment receipt with the ledger.",
        },
      ];
    return bridgeDefault(command, args);
  });
  render(<App />);
  fireEvent.click(
    await screen.findByRole("button", { name: "Search or jump to…" }),
  );
  const input = await screen.findByRole("combobox", {
    name: "Search tickets and destinations",
  });
  fireEvent.change(input, { target: { value: "payment" } });
  const tickets = await screen.findByRole("group", { name: "Tickets" });
  expect(
    within(tickets).getByRole("option", {
      name: /T-FV11.*In review.*Billing.*preserve the payment receipt/,
    }),
  ).toBeTruthy();
  expect(
    within(tickets).getByRole("option", {
      name: /T-FV12.*Todo.*payment export/,
    }),
  ).toBeTruthy();
  const documents = await screen.findByRole("group", { name: "Documents" });
  expect(
    within(documents).getByRole("option", {
      name: /Confirm the retry.*T-FV11.*Compare the payment receipt/,
    }),
  ).toBeTruthy();
});

test("an empty search can clear its query or close back to the unfinished Chat draft", async () => {
  bridge.invoke.mockImplementation(bridgeDefault);
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByRole("button", { name: "Chats" }));
  const draft = await screen.findByRole<HTMLTextAreaElement>("textbox", {
    name: "Describe a task or ask a question",
  });
  draft.focus();
  fireEvent.change(draft, {
    target: { value: "Remember the retry checklist" },
  });
  fireEvent.keyDown(draft, { key: "k", ctrlKey: true });
  const input = await screen.findByRole<HTMLInputElement>("combobox", {
    name: "Search tickets and destinations",
  });
  fireEvent.change(input, { target: { value: "unmatched title" } });
  expect(
    await screen.findByText("No tickets or destinations found."),
  ).toBeTruthy();
  expect(document.activeElement).toBe(input);
  await user.click(screen.getByRole("button", { name: "Clear search" }));
  expect(input.value).toBe("");
  expect(document.activeElement).toBe(input);
  fireEvent.change(input, { target: { value: "> new ticket" } });
  expect(screen.getByRole("option", { name: "New ticket" })).toBeTruthy();
  await user.keyboard("{Escape}");
  expect(input.value).toBe("");
  expect(document.activeElement).toBe(input);
  await user.keyboard("{Escape}");
  await waitFor(() => expect(document.activeElement).toBe(draft));
  expect(draft.value).toBe("Remember the retry checklist");
  fireEvent.keyDown(draft, { key: "k", ctrlKey: true });
  const reopened = await screen.findByRole("combobox", {
    name: "Search tickets and destinations",
  });
  fireEvent.change(reopened, { target: { value: "> new ticket" } });
  fireEvent.keyDown(reopened, { key: "Enter" });
  const create = await screen.findByRole("dialog", { name: "New ticket" });
  await user.click(within(create).getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(document.activeElement).toBe(draft));
  expect(draft.value).toBe("Remember the retry checklist");
});

test("command palette finds a linked sub-agent entry when filtering by 'sub-agent'", async () => {
  const ticket = bulkTicket(1, {
    reference: "T-FV11",
    title: "Callback routing",
  });
  bridge.invoke.mockImplementation(
    (command: string, args?: { reference?: string }) => {
      if (command === "search_tickets" || command === "find_tickets") {
        return [ticket];
      }
      if (command === "show_ticket" && args?.reference === "T-FV11") {
        return ticket;
      }
      return bridgeDefault(command, args);
    },
  );
  const { ChatClientContext } = await import("@/features/chats/client");
  const { chatState, createMockChatClient } =
    await import("@/features/chats/mock-client");
  const chats = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "c-auth",
          title: "Auth flow",
          sub_agents: [
            {
              id: "sa-check",
              title: "Review callback",
              status: "running",
              started_at: "2026-11-10T09:00:00Z",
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
      },
      {
        chat: chatState({
          id: "c-oauth",
          title: "OAuth cleanup",
          sub_agents: [
            {
              id: "sa-check-2",
              title: "Review callback",
              status: "running",
              started_at: "2026-11-10T09:05:00Z",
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
      },
    ],
    subAgentLinks: [
      { chatId: "c-auth", subAgentId: "sa-check", ticketId: ticket.id },
      { chatId: "c-oauth", subAgentId: "sa-check-2", ticketId: ticket.id },
    ],
  });
  render(
    <ChatClientContext value={chats}>
      <App />
    </ChatClientContext>,
  );
  fireEvent.click(await screen.findByText("T-FV11"));
  await screen.findByRole("textbox", { name: "Title" }, { timeout: 3000 });
  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  const input = await screen.findByRole("combobox", {
    name: "Search tickets and destinations",
  });
  fireEvent.change(input, { target: { value: "sub-agent" } });
  expect(
    await screen.findByRole("option", {
      name: /Open sub-agent, “Review callback” in “Auth flow”/,
    }),
  ).toBeTruthy();
  expect(
    await screen.findByRole("option", {
      name: /Open sub-agent, “Review callback” in “OAuth cleanup”/,
    }),
  ).toBeTruthy();
});

test.each(["Inbox", "Documents", "Plans", "Settings", "Files"])(
  "palette opens over %s and Enter opens All tickets with Ready selected",
  async (view) => {
    bridge.invoke.mockImplementation((command: string) =>
      command === "find_tickets" ? [bulkTicket(1)] : bridgeDefault(command),
    );
    render(<App />);
    await screen.findByRole("button", { name: "Artifacts" });
    if (view === "Files") await openFiles();
    else
      fireEvent.click(
        await screen.findByRole("button", { name: new RegExp(`^${view}$`) }),
      );
    fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
    const input = await screen.findByRole(
      "combobox",
      { name: "Search tickets and destinations" },
      { timeout: 3000 },
    );
    fireEvent.change(input, { target: { value: "Ready" } });
    await vi.waitFor(() =>
      expect(
        screen
          .getByRole("option", { name: /Ready/ })
          .getAttribute("aria-selected"),
      ).toBe("true"),
    );
    fireEvent.keyDown(input, { key: "Enter" });
    await vi.waitFor(() =>
      expect(
        screen
          .getByRole("button", { name: /^Filter by Ready/ })
          .getAttribute("aria-pressed"),
      ).toBe("true"),
    );
    expect(
      within(screen.getByRole("navigation", { name: "Workspace views" }))
        .getByRole("button", { name: /^All tickets/ })
        .getAttribute("aria-current"),
    ).toBe("page");
    await vi.waitFor(() =>
      expect(document.activeElement?.id).toBe("main-content"),
    );
  },
);

test("typing and overlays keep G keys; Mod K leaves a rich editor's link shortcut alone", async () => {
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "find_tickets")
      return [bulkTicket(1, { body: "A description" })];
    if (command === "show_ticket")
      return bulkTicket(1, { body: "A description" });
    return bridgeDefault(command);
  });
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /First/ }));
  const title = await screen.findByRole("textbox", { name: "Title" });
  title.focus();
  fireEvent.keyDown(title, { key: "g" });
  fireEvent.keyDown(title, { key: "i" });
  expect(
    screen
      .getByRole("button", { name: /^All tickets/ })
      .getAttribute("aria-current"),
  ).toBe("page");
  fireEvent.click(
    await screen.findByRole("group", { name: "Read description" }),
  );
  const editor = await screen.findByRole("textbox", {
    name: "Description rich text",
  });
  await screen.findByRole("button", { name: "Link" });
  await act(async () => {
    editor.focus();
  });
  fireEvent.keyDown(editor, { key: "k", metaKey: true });
  expect(await screen.findByLabelText("Or link an address")).toBeTruthy();
  expect(screen.queryByRole("dialog", { name: "Go anywhere" })).toBeNull();
  fireEvent.keyDown(screen.getByLabelText("Or link an address"), {
    key: "Escape",
  });
  fireEvent.keyDown(editor, { key: "Escape" });
  await vi.waitFor(() =>
    expect(screen.queryByRole("button", { name: "Done editing" })).toBeNull(),
  );
  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  const input = await screen.findByRole(
    "combobox",
    { name: "Search tickets and destinations" },
    { timeout: 3000 },
  );
  fireEvent.keyDown(input, { key: "g" });
  fireEvent.keyDown(input, { key: "i" });
  expect(screen.getByRole("dialog", { name: "Go anywhere" })).toBeTruthy();
});

test("G then C opens Chats", async () => {
  bridge.invoke.mockImplementation(bridgeDefault);
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient } = await import("@/features/chats/mock-client");
  render(
    <ChatClientContext.Provider value={createMockChatClient()}>
      <App />
    </ChatClientContext.Provider>,
  );
  const chatsEntry = await screen.findByRole("button", { name: "Chats" });
  fireEvent.keyDown(document.body, { key: "g" });
  fireEvent.keyDown(document.body, { key: "c" });
  await vi.waitFor(() =>
    expect(chatsEntry.getAttribute("aria-current")).toBe("page"),
  );
  await screen.findByRole("list", { name: "Chats" });
  expect(screen.queryByRole("dialog")).toBeNull();
  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  expect(
    await screen.findByRole(
      "combobox",
      { name: "Search tickets and destinations" },
      { timeout: 3000 },
    ),
  ).toBeTruthy();
});

test.each([
  { key: "z" },
  { key: "Shift", shiftKey: true },
  { key: "g", repeat: true },
  { key: "g", isComposing: true },
])(
  "an interrupted G sequence does not navigate ($key)",
  async (interruption) => {
    bridge.invoke.mockImplementation(bridgeDefault);
    render(<App />);
    await screen.findByRole("button", { name: "Artifacts" });
    fireEvent.keyDown(document.body, { key: "g" });
    fireEvent.keyDown(document.body, interruption);
    fireEvent.keyDown(document.body, { key: "i" });
    expect(
      screen
        .getByRole("button", { name: /^All tickets/ })
        .getAttribute("aria-current"),
    ).toBe("page");
  },
);

test("a G sequence expires after one second", async () => {
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  await screen.findByRole("button", { name: "Artifacts" });
  vi.useFakeTimers();
  fireEvent.keyDown(document.body, { key: "g" });
  await act(async () => vi.advanceTimersByTimeAsync(1001));
  fireEvent.keyDown(document.body, { key: "i" });
  expect(
    screen
      .getByRole("button", { name: /^All tickets/ })
      .getAttribute("aria-current"),
  ).toBe("page");
});

test("focused Ticket status key opens a scoped palette and Undo restores the status", async () => {
  let current = bulkTicket(1, { reference: "T-FV1", title: "Palette target" });
  bridge.invoke.mockImplementation(
    (command: string, args?: { patch?: { status?: string } }) => {
      if (command === "find_tickets") return [current];
      if (command === "show_ticket") return current;
      if (command === "change_ticket") {
        current = { ...current, status: args?.patch?.status ?? current.status };
        return current;
      }
      return bridgeDefault(command);
    },
  );
  render(<App />);
  const row = await screen.findByRole("button", { name: /Palette target/ });
  row.focus();
  fireEvent.keyDown(row, { key: "s" });
  const input = await screen.findByRole("combobox", {
    name: "Search tickets and destinations",
  });
  expect(await screen.findByText("Status of T-FV1")).toBeTruthy();
  fireEvent.keyDown(input, { key: "4" });
  expect(await screen.findByText("Moved T-FV1 to Done")).toBeTruthy();
  expect(bridge.invoke).toHaveBeenCalledWith(
    "change_ticket",
    expect.objectContaining({ reference: "T-FV1", patch: { status: "Done" } }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await vi.waitFor(() => expect(current.status).toBe("Todo"));
});

test("the palette keeps the ticket's archived Project selected", async () => {
  const current = bulkTicket(1, {
    reference: "T-FV1",
    title: "Palette archive target",
    project_id: "saved",
  });
  const projects = [
    { id: "saved", name: "Saved Project", archived: true, path: "", paths: [] },
    {
      id: "other",
      name: "Hidden Project",
      archived: true,
      path: "",
      paths: [],
    },
    { id: "active", name: "Open Project", path: "", paths: [] },
  ];
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "find_tickets") return [current];
    if (command === "show_ticket") return current;
    if (command === "list_projects") return projects;
    return bridgeDefault(command, args);
  });
  render(<App />);
  const row = await screen.findByRole("button", {
    name: /Palette archive target/,
  });
  row.focus();
  fireEvent.keyDown(row, { key: "p" });
  const input = await screen.findByRole("combobox", {
    name: "Search tickets and destinations",
  });
  const list = within(screen.getByRole("listbox"));
  expect(
    list
      .getAllByRole("option")
      .map((option) => option.getAttribute("aria-label")),
  ).toEqual(["Open Project", "Saved Project", "No project"]);
  expect(
    list.getByRole("option", { name: "Saved Project", selected: true }),
  ).toBeTruthy();
  expect(list.getByText("Archived")).toBeTruthy();
  fireEvent.keyDown(input, { key: "Enter" });
  await vi.waitFor(() =>
    expect(
      screen.queryByRole("combobox", {
        name: "Search tickets and destinations",
      }),
    ).toBeNull(),
  );
  expect(
    bridge.invoke.mock.calls.some(([command]) => command === "change_ticket"),
  ).toBe(false);
});

test("the Project palette checks the current assignment before treating the selected Project as unchanged", async () => {
  const listed = bulkTicket(1, {
    reference: "T-FV1",
    title: "Project palette target",
    project_id: "original",
  });
  const projects = [
    { id: "original", name: "Original Project", path: "", paths: [] },
    { id: "other", name: "Another Project", path: "", paths: [] },
  ];
  let current = { ...listed, project_id: "original" };
  const change = vi
    .fn()
    .mockReturnValue({ kind: "applied", change: "moved", tickets: [listed] });
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "find_tickets") return [listed];
    if (command === "show_ticket") return current;
    if (command === "list_projects") return projects;
    if (command === "change_tickets") return change(args);
    return bridgeDefault(command, args);
  });
  render(<App />);
  const row = await screen.findByRole("button", {
    name: /Project palette target/,
  });
  row.focus();
  fireEvent.keyDown(row, { key: "p" });
  const input = await screen.findByRole("combobox", {
    name: "Search tickets and destinations",
  });
  expect(
    screen.getByRole("option", { name: "Original Project", selected: true }),
  ).toBeTruthy();
  current = { ...listed, project_id: "other" };
  fireEvent.keyDown(input, { key: "Enter" });
  await waitFor(() =>
    expect(change).toHaveBeenCalledWith(
      expect.objectContaining({
        request: {
          tickets: ["T-FV1"],
          to: { kind: "project", id: "original" },
        },
      }),
    ),
  );
});

test("an earlier Project assignment check leaves a reopened palette alone", async () => {
  const ticket = bulkTicket(1, {
    reference: "T-FV1",
    title: "Project check target",
    project_id: "original",
  });
  const project = {
    id: "original",
    name: "Original Project",
    path: "",
    paths: [],
  };
  let deferred: Promise<unknown> | null = null;
  let finish!: (value: typeof ticket) => void;
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "find_tickets") return [ticket];
    if (command === "show_ticket") return deferred ?? ticket;
    if (command === "list_projects") return [project];
    return bridgeDefault(command, args);
  });
  render(<App />);
  const row = await screen.findByRole("button", {
    name: /Project check target/,
  });
  const open = () => {
    row.focus();
    fireEvent.keyDown(row, { key: "p" });
    return screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    });
  };
  const input = await open();
  deferred = new Promise((resolve) => {
    finish = resolve;
  });
  fireEvent.keyDown(input, { key: "Enter" });
  deferred = null;
  fireEvent.keyDown(input, { key: "Escape" });
  await waitFor(() =>
    expect(
      screen.queryByRole("combobox", {
        name: "Search tickets and destinations",
      }),
    ).toBeNull(),
  );

  const reopened = await open();
  await act(async () => finish(ticket));
  expect(
    screen.getByRole("combobox", { name: "Search tickets and destinations" }),
  ).toBe(reopened);
});

test("a palette status change shows on the list row at once, before the list is read again", async () => {
  vi.useFakeTimers();
  let current = bulkTicket(1, { reference: "T-FV1", title: "Palette target" });
  // After the write the list read is still on its way.
  let listRead: Promise<unknown> | null = null;
  bridge.invoke.mockImplementation(
    (command: string, args?: { patch?: { status?: string } }) => {
      if (command === "find_tickets")
        return listRead ?? Promise.resolve([current]);
      if (command === "show_ticket") return current;
      if (command === "change_ticket") {
        current = { ...current, status: args?.patch?.status ?? current.status };
        listRead = new Promise(() => {});
        return current;
      }
      return bridgeDefault(command);
    },
  );
  const turn = () =>
    act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
  render(<App />);
  await turn();
  const row = screen.getByRole("button", { name: /Palette target/ });
  row.focus();
  fireEvent.keyDown(row, { key: "s" });
  await turn();
  fireEvent.keyDown(
    screen.getByRole("combobox", { name: "Search tickets and destinations" }),
    { key: "4" },
  );
  for (let i = 0; i < 4; i += 1) await turn();
  expect(screen.getByText("Moved T-FV1 to Done")).toBeTruthy();
  // The row keeps its place (the list holds a moved row still), but shows the new status.
  expect(
    screen
      .getByRole("button", { name: /Palette target/ })
      .getAttribute("data-status"),
  ).toBe("Done");
});

test.each([
  [
    "p",
    "Project",
    "Next project",
    "change_tickets",
    {
      request: {
        tickets: ["T-FV1"],
        to: { kind: "project", id: "project-next" },
      },
    },
  ],
  ["l", "Plan", "Next Plan", "set_plan", { plan: "plan-next" }],
  ["t", "Tags", "polish", "add_tag", { tag: "polish" }],
  ["h", "Reminder", "Tomorrow", "set_reminder", {}],
])(
  "focused Ticket %s key applies %s, restores focus and offers Undo",
  async (key, scope, label, command, expected) => {
    const current = bulkTicket(1, {
      reference: "T-FV1",
      title: "Palette target",
    });
    bridge.invoke.mockImplementation(
      (name: string, args?: { reference?: string; id?: string }) => {
        if (name === "find_tickets") return [current];
        if (name === "change_tickets")
          return {
            kind: "applied",
            change: "project-move",
            tickets: [{ ...current, project_id: "project-next" }],
          };
        if (name === "undo_change_tickets")
          return { tickets: [current], skipped_tickets: [] };
        if (
          name === "show_ticket" ||
          name === "change_ticket" ||
          name === "set_plan" ||
          name === "add_tag" ||
          name === "remove_tag"
        )
          return current;
        if (name === "set_reminder") return null;
        if (name === "list_projects")
          return [
            {
              id: "project-next",
              name: "Next project",
              path: "/next",
              paths: ["/next"],
            },
          ];
        if (name === "list_plans")
          return [
            {
              id: "plan-next",
              name: "Next Plan",
              archived: false,
              purpose: "",
            },
          ];
        if (name === "search_tags") return ["polish"];
        return bridgeDefault(name, args);
      },
    );
    render(<App />);
    const row = await screen.findByRole("button", { name: /Palette target/ });
    row.focus();
    fireEvent.keyDown(row, { key });
    expect(await screen.findByText(`${scope} of T-FV1`)).toBeTruthy();
    fireEvent.click(
      await screen.findByRole("option", { name: new RegExp(`^${label}`) }),
    );
    await waitFor(() => {
      expect(screen.queryByRole("dialog", { name: "Go anywhere" })).toBeNull();
      expect(document.activeElement).toBe(row);
    });
    const undo = await screen.findByRole("button", { name: "Undo" });
    expect(bridge.invoke).toHaveBeenCalledWith(
      command,
      expect.objectContaining(
        command === "change_tickets"
          ? { requestId: expect.any(String), ...expected }
          : { reference: "T-FV1", ...expected },
      ),
    );
    bridge.invoke.mockClear();
    fireEvent.click(undo);
    if (command === "change_tickets") {
      await vi.waitFor(() =>
        expect(bridge.invoke).toHaveBeenCalledWith("undo_change_tickets", {
          requestId: expect.any(String),
          change: "project-move",
        }),
      );
    } else {
      const undoCommand = command === "add_tag" ? "remove_tag" : command;
      await vi.waitFor(() =>
        expect(bridge.invoke).toHaveBeenCalledWith(
          undoCommand,
          expect.objectContaining({ reference: "T-FV1" }),
        ),
      );
    }
  },
);

test("a closed palette stops reading its Ticket when the workspace changes", async () => {
  vi.useFakeTimers();
  paletteTickets();
  render(<App />);
  const turn = () =>
    act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
  await turn();
  const row = screen.getByRole("button", { name: /Focused Ticket/ });
  row.focus();
  fireEvent.keyDown(row, { key: "k", ctrlKey: true });
  await turn();
  const input = screen.getByRole("combobox", {
    name: "Search tickets and destinations",
  });
  await turn();
  fireEvent.keyDown(input, { key: "Escape" });
  await turn();
  expect(
    screen.queryByRole("combobox", { name: "Search tickets and destinations" }),
  ).toBeNull();
  const reads = () =>
    bridge.invoke.mock.calls.filter(
      ([command, args]) =>
        command === "show_ticket" &&
        (args as { reference: string }).reference === "T-KQ2",
    ).length;
  const before = reads();
  // Every poll sees a moved token, so each is a change made elsewhere.
  for (let poll = 0; poll < 3; poll += 1)
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000);
    });
  expect(reads()).toBe(before);
});

test("palette actions come first, > excludes ticket search, and Tab and Backspace stay in the palette", async () => {
  paletteTickets();
  render(<App />);
  const row = await screen.findByRole("button", { name: /Focused Ticket/ });
  row.focus();
  fireEvent.keyDown(row, { key: "k", ctrlKey: true });
  const input = await screen.findByRole("combobox", {
    name: "Search tickets and destinations",
  });
  const status = await screen.findByRole("option", { name: /Change status/ });
  expect(screen.getAllByRole("option")[0]).toBe(status);
  fireEvent.keyDown(input, { key: "Tab" });
  expect(await screen.findByText("Status of T-KQ2")).toBeTruthy();
  fireEvent.keyDown(input, { key: "Backspace" });
  expect(
    await screen.findByRole("option", { name: /Change status/ }),
  ).toBeTruthy();
  bridge.invoke.mockClear();
  fireEvent.change(input, { target: { value: "> status" } });
  expect(screen.getByRole("option", { name: /Change status/ })).toBeTruthy();
  expect(screen.queryByRole("group", { name: "Tickets" })).toBeNull();
  expect(
    bridge.invoke.mock.calls.some(([command]) => command === "search_tickets"),
  ).toBe(false);
  fireEvent.click(screen.getByRole("option", { name: /Change status/ }));
  expect(await screen.findByText("Status of T-KQ2")).toBeTruthy();
  fireEvent.keyDown(input, { key: "Escape" });
  expect(screen.getByRole("option", { name: /Change status/ })).toBeTruthy();
  expect(document.activeElement).toBe(input);
});

test.each(["Todo", "Duplicate"])(
  "Duplicate from %s chooses the existing canonical-ticket review without a direct status write",
  async (status) => {
    paletteTickets("KQ", status);
    render(<App />);
    const row = await screen.findByRole("button", { name: /Focused Ticket/ });
    row.focus();
    fireEvent.keyDown(row, { key: "s" });
    fireEvent.click(
      await screen.findByRole("option", {
        name: /^(Mark as duplicate|Change canonical ticket)/,
      }),
    );
    expect(
      await screen.findByRole("dialog", { name: "Mark T-KQ2 as a duplicate" }),
    ).toBeTruthy();
    expect(
      bridge.invoke.mock.calls.some(([command]) => command === "change_ticket"),
    ).toBe(false);
  },
);

test("Copy reference exposes its shortcut in the header tooltip and accessible metadata", async () => {
  const user = userEvent.setup();
  paletteTickets();
  render(<App />);
  await user.click(await screen.findByRole("button", { name: /Open Ticket/ }));
  const copy = await screen.findByRole("button", { name: "Copy reference" });
  expect(copy.getAttribute("aria-keyshortcuts")).toBe("Control+Shift+C");
  await user.hover(copy);
  const tooltip = await screen.findByRole("tooltip");
  expect(tooltip.textContent).toContain("Copy reference");
  expect(tooltip.textContent).toContain("Ctrl+Shift+C");
});

test("copy reference prefers the focused row over the open Ticket", async () => {
  paletteTickets();
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText },
  });
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /Open Ticket/ }));
  await screen.findByRole("textbox", { name: "Title" });
  const focused = screen.getByRole("button", { name: /Focused Ticket/ });
  focused.focus();
  fireEvent.keyDown(focused, { key: "C", ctrlKey: true, shiftKey: true });
  expect(writeText).toHaveBeenCalledWith("T-KQ2");
  fireEvent.keyDown(focused, { key: "p" });
  expect(await screen.findByText("Project of T-KQ2")).toBeTruthy();
});

test("property keys leave typing and existing dialogs alone", async () => {
  paletteTickets();
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /Open Ticket/ }));
  const title = await screen.findByRole("textbox", { name: "Title" });
  fireEvent.keyDown(title, { key: "s" });
  expect(screen.queryByRole("dialog")).toBeNull();
  title.blur();
  fireEvent.keyDown(document.body, { key: "c" });
  const dialog = await screen.findByRole("dialog");
  fireEvent.keyDown(dialog, { key: "h" });
  expect(
    screen.queryByRole("combobox", { name: "Search tickets and destinations" }),
  ).toBeNull();
});

test("workspace Retry keeps the band and Details until a writable check succeeds", async () => {
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  await screen.findByRole("button", { name: /^All tickets/ });
  act(() => reportWorkspaceFailure("workspace_read_only", "raw readonly"));
  const message = "This workspace is read-only. Changes can't be saved.";
  const band = screen.getByText(message).closest("[data-slot=workspace-band]")!;
  fireEvent.click(
    within(band as HTMLElement).getByRole("button", { name: "Details" }),
  );
  const details = await screen.findByRole("dialog", {
    name: "Failure details",
  });
  expect(details.textContent).toContain("raw readonly");
  expect(band.contains(details)).toBe(false);
  expect(
    within(details).getByRole("button", { name: "Copy details" }),
  ).toBeTruthy();
  fireEvent.keyDown(details, { key: "Escape" });
  let finish: ((value: unknown) => void) | undefined;
  bridge.invoke.mockImplementation((command: string) =>
    command === "sidebar_counts"
      ? new Promise((resolve) => {
          finish = resolve;
        })
      : bridgeDefault(command),
  );
  fireEvent.click(
    within(band as HTMLElement).getByRole("button", { name: "Retry" }),
  );
  expect(screen.getByText(message)).toBeTruthy();
  await vi.waitFor(() => expect(finish).toBeTypeOf("function"));
  await act(async () => finish?.(bridgeDefault("sidebar_counts")));
  await vi.waitFor(() => expect(screen.queryByText(message)).toBeNull());
});

test("failed workspace Retry keeps its band and a later success cannot clear a newer failure", async () => {
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  await screen.findByRole("button", { name: /^All tickets/ });
  act(() => reportWorkspaceFailure("workspace_read_only", "raw readonly"));
  const message = "This workspace is read-only. Changes can't be saved.";
  let rejectCheck: ((reason: unknown) => void) | undefined;
  bridge.invoke.mockImplementation((command: string) =>
    command === "sidebar_counts"
      ? new Promise((_, reject) => {
          rejectCheck = reject;
        })
      : bridgeDefault(command),
  );
  const band = screen
    .getByText(message)
    .closest("[data-slot=workspace-band]") as HTMLElement;
  fireEvent.click(within(band).getByRole("button", { name: "Retry" }));
  expect(screen.getByText(message)).toBeTruthy();
  await vi.waitFor(() => expect(rejectCheck).toBeTypeOf("function"));
  await act(async () =>
    rejectCheck?.({ code: "workspace_read_only", message: "raw readonly" }),
  );
  expect(screen.getByText(message)).toBeTruthy();
  let finish: ((value: unknown) => void) | undefined;
  bridge.invoke.mockImplementation((command: string) =>
    command === "sidebar_counts"
      ? new Promise((resolve) => {
          finish = resolve;
        })
      : bridgeDefault(command),
  );
  fireEvent.click(within(band).getByRole("button", { name: "Retry" }));
  await vi.waitFor(() => expect(finish).toBeTypeOf("function"));
  // Even another failure with the same words belongs to a newer attempt.
  act(() => reportWorkspaceFailure("workspace_read_only", "raw readonly"));
  await act(async () => finish?.(bridgeDefault("sidebar_counts")));
  expect(screen.getByText(message)).toBeTruthy();
});

test("workspace Retry protects queued Capture edits before clearing the band", async () => {
  await import("@/features/markdown/MarkdownEditor");
  vi.useFakeTimers();
  let writable = false;
  let release: (() => void) | undefined;
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  bridge.invoke.mockImplementation(
    async (
      command: string,
      args?: { draft?: { revision: number }; body?: string },
    ) => {
      if (command === "draft_retentions") return [];
      if (command === "draft_cutover_pending") return false;
      if (command === "retain_draft") {
        if (!writable)
          throw { code: "workspace_read_only", message: "raw readonly" };
        await gate;
        return { ...args?.draft, revision: (args?.draft?.revision ?? 0) + 1 };
      }
      if (command === "save_document")
        return {
          id: "queued-capture",
          title: null,
          body: args?.body ?? "",
          created_at: "2030-01-01",
          updated_at: "2030-01-01",
          trashed: false,
        };
      return bridgeDefault(command);
    },
  );
  render(
    <DraftRecoveryProvider>
      <App />
    </DraftRecoveryProvider>,
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.keyDown(window, { key: "N", ctrlKey: true, shiftKey: true });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("button", { name: "Edit Markdown source" }));
  const editor = screen.getByRole("textbox", { name: "Your thought source" });
  fireEvent.change(editor, { target: { value: "First draft" } });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(400);
  });
  fireEvent.change(editor, { target: { value: "Keep the newer draft too" } });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const message = "This workspace is read-only. Changes can't be saved.";
  const band = screen
    .getByText(message)
    .closest("[data-slot=workspace-band]") as HTMLElement;
  writable = true;
  bridge.invoke.mockClear();
  fireEvent.click(within(band).getByRole("button", { name: "Retry" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByText(message)).toBeTruthy();
  expect(
    bridge.invoke.mock.calls.some(([command]) => command === "sidebar_counts"),
  ).toBe(false);
  expect(editor).toHaveProperty("value", "Keep the newer draft too");
  await act(async () => {
    release?.();
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.queryByText(message)).toBeNull();
  expect(editor).toHaveProperty("value", "Keep the newer draft too");
});

test("reading another view cannot dismiss a workspace lock while Retry is still pending", async () => {
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  await screen.findByRole("button", { name: /^All tickets/ });
  act(() => reportWorkspaceFailure("workspace_locked", "raw locked"));
  let reject: ((reason: unknown) => void) | undefined;
  bridge.invoke.mockImplementation((command: string, args) =>
    command === "sidebar_counts"
      ? new Promise((_, fail) => {
          reject = fail;
        })
      : bridgeDefault(command, args),
  );
  const message =
    "Another ticketd operation is using this workspace. Changes can't be saved right now.";
  const band = screen
    .getByText(message)
    .closest("[data-slot=workspace-band]") as HTMLElement;
  fireEvent.click(within(band).getByRole("button", { name: "Retry" }));
  await vi.waitFor(() => expect(reject).toBeTypeOf("function"));
  fireEvent.click(screen.getByRole("button", { name: "Documents" }));
  await screen.findByRole("heading", { name: "Documents" });
  expect(screen.getByText(message)).toBeTruthy();
  await act(async () =>
    reject?.({ code: "workspace_locked", message: "raw locked" }),
  );
  expect(screen.getByText(message)).toBeTruthy();
});

test("startup permission recovery opens the App without a stale workspace band", async () => {
  let readable = false;
  bridge.invoke.mockImplementation((command: string, args) => {
    if (command === "draft_retentions") {
      if (!readable)
        throw {
          code: "workspace_unreadable",
          message: "raw permission denied",
        };
      return [];
    }
    if (command === "draft_cutover_pending") return false;
    return bridgeDefault(command, args);
  });
  render(
    <DraftRecoveryProvider>
      <App />
    </DraftRecoveryProvider>,
  );
  await screen.findByRole("heading", {
    name: "ticketd can't open this workspace",
  });
  readable = true;
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await screen.findByRole("button", { name: /^All tickets/ });
  // The band clears once the write-access check after the reopen settles.
  await vi.waitFor(() =>
    expect(
      screen.queryByText(
        "ticketd can't read this workspace file. Changes can't be saved.",
      ),
    ).toBeNull(),
  );
});

test.each(["palette", "chip"])(
  "%s custom reminder refuses past times and rechecks an expired draft before saving",
  async (route) => {
    paletteTickets();
    const now = vi
      .spyOn(Date, "now")
      .mockReturnValue(new Date(2030, 0, 1, 10).getTime());
    try {
      render(<App />);
      const row = await screen.findByRole("button", { name: /Focused Ticket/ });
      if (route === "palette") {
        row.focus();
        fireEvent.keyDown(row, { key: "h" });
      } else {
        fireEvent.click(row);
        fireEvent.keyDown(
          await screen.findByRole("button", { name: "Add ticket property" }),
          { key: "Enter" },
        );
        fireEvent.click(
          await screen.findByRole("menuitem", { name: "Reminder" }),
        );
      }
      fireEvent.click(await screen.findByRole("option", { name: "Custom…" }));
      const field = await screen.findByLabelText("Date and time");
      fireEvent.change(field, { target: { value: "2030-01-01T09:00" } });
      expect(
        screen.getByText("This time has passed. Choose a future time."),
      ).toBeTruthy();
      expect(
        screen.getByRole("button", { name: "Set reminder" }),
      ).toHaveProperty("disabled", true);
      fireEvent.change(field, { target: { value: "2030-01-01T11:00" } });
      const submit = screen.getByRole("button", { name: "Set reminder" });
      if (route === "chip") {
        const reminder = screen.getByRole("dialog", {
          name: "Reminder choices",
        });
        expect(
          reminder
            .querySelector('[data-slot="popover-footer-trailing"]')
            ?.contains(submit),
        ).toBe(true);
      }
      expect(submit).toHaveProperty("disabled", false);
      now.mockReturnValue(new Date(2030, 0, 1, 12).getTime());
      fireEvent.click(submit);
      expect(
        screen.getByText("This time has passed. Choose a future time."),
      ).toBeTruthy();
      expect(
        bridge.invoke.mock.calls.some(
          ([command]) => command === "set_reminder",
        ),
      ).toBe(false);
    } finally {
      now.mockRestore();
    }
  },
);

test("Reminder H retries the same due time and request, then Undo restores its original due time", async () => {
  const user = userEvent.setup();
  const originalDue = "2030-01-01T09:00:00Z";
  let failed = false;
  bridge.invoke.mockImplementation((command: string, args) => {
    if (command === "find_tickets") return [bulkTicket(1)];
    if (command === "show_ticket") return bulkTicket(1);
    if (command === "reminder") return originalDue;
    if (command === "set_reminder") {
      if (!failed) {
        failed = true;
        throw new Error("Reminder temporarily unavailable");
      }
      return null;
    }
    return bridgeDefault(command, args);
  });
  render(<App />);
  const row = await screen.findByRole("button", { name: /First/ });
  row.focus();
  await user.keyboard("h");
  await user.click(await screen.findByRole("option", { name: /^Tomorrow/ }));
  await user.click(await screen.findByRole("button", { name: "Retry" }));
  const requests = bridge.invoke.mock.calls.filter(
    ([command]) => command === "set_reminder",
  );
  expect(requests).toHaveLength(2);
  expect(requests[0]?.[1]).toEqual(requests[1]?.[1]);
  await user.click(await screen.findByRole("button", { name: "Undo" }));
  await vi.waitFor(() =>
    expect(bridge.invoke).toHaveBeenCalledWith(
      "set_reminder",
      expect.objectContaining({ reference: "T-KQ1", dueAt: originalDue }),
    ),
  );
});

test("reminder drill-in shares custom local-time scheduling with the existing reminder picker", async () => {
  paletteTickets();
  const original = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    (command: string, args?: { reference?: string }) =>
      command === "set_reminder" ? null : original(command, args),
  );
  render(<App />);
  const row = await screen.findByRole("button", { name: /Focused Ticket/ });
  row.focus();
  fireEvent.keyDown(row, { key: "h" });
  fireEvent.click(await screen.findByRole("option", { name: "Custom…" }));
  const field = await screen.findByLabelText("Date and time");
  fireEvent.change(field, { target: { value: "2030-01-01T12:00" } });
  fireEvent.click(screen.getByRole("button", { name: "Set reminder" }));
  await vi.waitFor(() =>
    expect(bridge.invoke).toHaveBeenCalledWith(
      "set_reminder",
      expect.objectContaining({
        reference: "T-KQ2",
        dueAt: new Date(2030, 0, 1, 12).toISOString(),
      }),
    ),
  );
});

test.each([
  ["s", "Status"],
  ["p", "Project"],
  ["l", "Plan"],
  ["t", "Tags"],
  ["h", "Reminder"],
])(
  "board property key %s targets the focused card and returns focus after Escape",
  async (key, scope) => {
    paletteTickets();
    act(() => setPreference("ticketLayout", "board"));
    render(<App />);
    const card = (
      await screen.findAllByRole("button", { name: /Focused Ticket/ })
    ).find((button) => button.hasAttribute("data-board-reference"))!;
    card.focus();
    fireEvent.keyDown(card, { key });
    expect(await screen.findByText(`${scope} of T-KQ2`)).toBeTruthy();
    const input = screen.getByRole("combobox", {
      name: "Search tickets and destinations",
    });
    fireEvent.keyDown(input, { key: "Escape" });
    await vi.waitFor(() => expect(document.activeElement).toBe(card));
  },
);

test("R opens the update composer on the open Ticket", async () => {
  paletteTickets("UP");
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /Open Ticket/ }));
  await screen.findByRole("textbox", { name: "Title" });
  fireEvent.keyDown(document.body, { key: "r" });
  expect(
    await screen.findByRole("textbox", { name: /New update/ }),
  ).toBeTruthy();
  expect(screen.queryByRole("dialog")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
});

test.each([
  ["s", "Status"],
  ["p", "Project"],
  ["l", "Plan"],
  ["t", "Tags"],
  ["h", "Reminder"],
])(
  "open Ticket property key %s is scoped to the Ticket",
  async (key, scope) => {
    paletteTickets();
    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: /Open Ticket/ }));
    await screen.findByRole("textbox", { name: "Title" });
    fireEvent.keyDown(document.body, { key });
    expect(await screen.findByText(`${scope} of T-KQ1`)).toBeTruthy();
  },
);

test("a read-only workspace disables palette mutations and R keeps the composer closed", async () => {
  paletteTickets("RO");
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /Open Ticket/ }));
  await screen.findByRole("textbox", { name: "Title" });
  act(() => reportWorkspaceFailure("workspace_read_only", "Read only"));
  fireEvent.keyDown(document.body, { key: "r" });
  expect(screen.queryByRole("textbox", { name: /New update/ })).toBeNull();
  fireEvent.keyDown(document.body, { key: "s" });
  const done = await screen.findByRole("option", { name: "Done" });
  expect(done.getAttribute("aria-disabled")).toBe("true");
  fireEvent.keyDown(
    screen.getByRole("combobox", { name: "Search tickets and destinations" }),
    { key: "4" },
  );
  expect(
    bridge.invoke.mock.calls.some(([command]) => command === "change_ticket"),
  ).toBe(false);
});

test("palette offers the focused Ticket's linked Chat and opens that Chat", async () => {
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient, chatState } =
    await import("@/features/chats/mock-client");
  const tickets = paletteTickets();
  const client = createMockChatClient({
    records: tickets.map((ticket) => ({
      kind: "ticket",
      id: ticket.id,
      reference: ticket.reference,
      title: ticket.title!,
      status: ticket.status,
    })),
    chats: [
      {
        chat: chatState({
          id: "linked-chat",
          title: "Polish focused Ticket",
          links: [
            {
              kind: "ticket",
              id: "2",
              reference: "T-KQ2",
              title: "Focused Ticket",
              status: "Todo",
            },
          ],
        }),
      },
    ],
  });
  const open = vi.spyOn(client, "openChat");
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  const row = await screen.findByRole("button", { name: /Focused Ticket/ });
  row.focus();
  fireEvent.keyDown(row, { key: "k", ctrlKey: true });
  fireEvent.click(
    await screen.findByRole("option", {
      name: /Open its Chat, “Polish focused Ticket”/,
    }),
  );
  await vi.waitFor(() =>
    expect(open.mock.calls.map(([id]) => id)).toContain("linked-chat"),
  );
});

test("sidebar jump opens the palette and footer icons navigate", async () => {
  bridge.invoke.mockImplementation((command: string) =>
    command === "list_trash" ? [] : bridgeDefault(command),
  );
  render(<App />);
  const jump = await screen.findByRole("button", {
    name: "Search or jump to…",
  });
  fireEvent.click(jump);
  expect(
    await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    }),
  ).toBeTruthy();
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  await vi.waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  fireEvent.click(screen.getByRole("button", { name: "Trash" }));
  expect(await screen.findByRole("heading", { name: "Trash" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  expect(
    await screen.findByRole("navigation", { name: "Settings sections" }),
  ).toBeTruthy();
});

test("read-only creation explains the disabled sidebar action and C cannot open it", async () => {
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  await screen.findByRole("button", { name: "Search or jump to…" });
  act(() => reportWorkspaceFailure("workspace_read_only", "Read only"));
  const create = screen.getAllByRole("button", { name: "New ticket" })[0]!;
  expect(create.getAttribute("aria-disabled")).toBe("true");
  expect(create.getAttribute("aria-description")).toBe(
    "The workspace is read-only",
  );
  fireEvent.click(create);
  fireEvent.keyDown(document.body, { key: "c" });
  expect(screen.queryByRole("dialog", { name: "New ticket" })).toBeNull();
});

test("first-run sidebar omits zero counts and keeps empty scope directories available", async () => {
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  const all = await screen.findByRole("button", { name: "All tickets" });
  expect(all.textContent?.trim()).toBe("All tickets");
  expect(screen.queryByRole("button", { name: /^Ready/ })).toBeNull();
  expect(screen.queryByRole("button", { name: /^In progress/ })).toBeNull();
  expect(screen.getByRole("button", { name: "Projects" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Plans" })).toBeTruthy();
  expect(await screen.findByText("No projects yet")).toBeTruthy();
  expect(await screen.findByText("No plans yet")).toBeTruthy();
  expect(screen.queryByText("Archived Plans")).toBeNull();
});

test("narrow header Search opens the shared palette outside the navigation sheet", async () => {
  viewportState.narrowViewport = true;
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Search" }));
  expect(
    await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    }),
  ).toBeTruthy();
});

test("sidebar and palette share full Plan progress and omit archived rows", async ({
  onTestFinished,
}) => {
  const { restore } = dialogAnimationSignals();
  onTestFinished(restore);
  const token = vi.spyOn(bridge.token, "next").mockReturnValue(0);
  onTestFinished(() => token.mockRestore());
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans")
        return [
          { id: "P-1", name: "Board polish", archived: false },
          { id: "P-2", name: "Old plan", archived: true },
          { id: "P-3", name: "Next step", archived: false },
        ];
      if (command === "active_plan_counts")
        return {
          "P-1": {
            todo: 2,
            in_progress: 1,
            in_review: 1,
            done: 1,
            canceled: 2,
            duplicate: 1,
          },
          "P-3": counted({}),
        };
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  const sidebarPlans = within(
    await screen.findByRole("navigation", { name: "Plan scopes" }),
  );
  const plan = await sidebarPlans.findByRole("button", {
    name: /^Board polish/,
  });
  expect(bridge.invoke.mock.calls.map(([command]) => command)).not.toContain(
    "show_plan",
  );
  await vi.waitFor(() => expect(plan.textContent).toContain("1/5"));
  expect(screen.queryByText("Old plan")).toBeNull();
  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  const input = await screen.findByRole("combobox", {
    name: "Search tickets and destinations",
  });
  const destination = screen.getByRole("option", { name: /Board polish/ });
  expect(destination.textContent).toContain("1 of 5 done");
  expect(screen.queryByText("Old plan")).toBeNull();
  fireEvent.change(input, { target: { value: "Board" } });
  expect(
    within(destination).getByText("Board", { selector: "mark" }),
  ).toBeTruthy();
  fireEvent.change(input, { target: { value: "Board polish" } });
  expect(
    within(destination).getByText("Board polish", { selector: "mark" }),
  ).toBeTruthy();
  expect(destination.textContent).toContain("1 of 5 done");
  expect(
    await screen.findByRole("option", { name: /Board polish.*1\/5/ }),
  ).toBeTruthy();
  fireEvent.keyDown(input, { key: "Escape" }); // Clear the search.
  fireEvent.keyDown(input, { key: "Escape" });
  const dialog = input.closest('[role="dialog"]')!;
  expect(dialog.getAttribute("data-state")).toBe("closed");
  expect(dialog.contains(destination)).toBe(true);
  expect(destination.textContent).toContain("1 of 5 done");

  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  expect(dialog.getAttribute("data-state")).toBe("open");
  expect(destination.textContent).toContain("1 of 5 done");
  expect(
    bridge.invoke.mock.calls.filter(
      ([command]) =>
        command === "show_plan" || command === "active_plan_counts",
    ),
  ).toEqual([["active_plan_counts", { ids: ["P-1", "P-3"] }]]);
});

test("palette keeps stale Plan progress and offers one keyboard Retry until recovery", async ({
  onTestFinished,
}) => {
  vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
  const user = userEvent.setup();
  const token = vi.spyOn(bridge.token, "next").mockReturnValue(0);
  onTestFinished(() => token.mockRestore());
  const plans = [
    { id: "p1", name: "Launch", archived: false },
    { id: "p2", name: "Follow up", archived: false },
  ];
  let fail = false;
  let progress = counted({ todo: 1, done: 1 });
  let batches = 0;
  bridge.invoke.mockImplementation((command: string, args) => {
    if (command === "list_plans") return plans;
    if (command === "active_plan_counts") {
      batches++;
      if (fail) throw new Error("temporary failure");
      return { p1: progress, p2: counted({}) };
    }
    return bridgeDefault(command, args);
  });
  render(<App />);
  const tick = (ms: number) => act(async () => vi.advanceTimersByTimeAsync(ms));
  await tick(10);
  const sidebar = screen.getByRole("button", { name: "Launch" });
  expect(sidebar.textContent).toContain("1/2");
  fail = true;
  token.mockReturnValue(1);
  await tick(2000);
  const open = async () => {
    fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
    await tick(10);
    return screen.getByRole("combobox", {
      name: "Search tickets and destinations",
    });
  };
  const input = await open();
  const retry = () => screen.getByRole("button", { name: "Retry" });
  expect(screen.getByText(/Couldn't load Plan progress/)).toBeTruthy();
  expect(retry()).toBeTruthy();
  fireEvent.keyDown(input, { key: "Escape" });
  await tick(10);
  const reopened = await open();
  const row = screen.getByRole("option", { name: /Launch/ });
  expect(row.textContent).toContain("1 of 2 done");
  expect(batches).toBe(2);

  await user.tab();
  expect(document.activeElement).toBe(retry());
  await user.keyboard("{Enter}");
  await tick(4000);
  expect(document.activeElement).toBe(reopened);
  expect(batches).toBe(3);
  expect(row.textContent).toContain("1 of 2 done");
  fail = false;
  progress = counted({ done: 2 });
  fireEvent.click(retry());
  await tick(10);
  expect(row.textContent).toContain("2 of 2 done");
  expect(sidebar.textContent).toContain("2/2");
  expect(screen.queryByText(/Couldn't load Plan progress/)).toBeNull();
  expect(batches).toBe(4);

  fireEvent.keyDown(reopened, { key: "Escape" });
  await tick(10);
  progress = counted({ done: 3 });
  token.mockReturnValue(2);
  await tick(2000);
  expect(sidebar.textContent).toContain("3/3");
  await open();
  expect(screen.getByRole("option", { name: /Launch/ }).textContent).toContain(
    "3 of 3 done",
  );
  expect(batches).toBe(5);
});

test("palette cycles lookup errors and keeps Plan progress visible after search recovers", async ({
  onTestFinished,
}) => {
  const user = userEvent.setup();
  const token = vi.spyOn(bridge.token, "next").mockReturnValue(0);
  onTestFinished(() => token.mockRestore());
  let failSearch = true;
  bridge.invoke.mockImplementation((command: string, args) => {
    if (command === "list_plans")
      return [{ id: "p1", name: "Launch", archived: false }];
    if (command === "active_plan_counts") throw new Error("private Plan cause");
    if (command === "search_documents" && failSearch)
      throw new Error("private search cause");
    return bridgeDefault(command, args);
  });
  render(<App />);
  await screen.findByRole("button", { name: "Launch" });
  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  const input = await screen.findByRole("combobox", {
    name: "Search tickets and destinations",
  });
  fireEvent.change(input, { target: { value: "unmatched title" } });
  const next = await screen.findByRole("button", {
    name: "Next error, 1 of 2",
  });
  const alert = within(screen.getByRole("alert"));
  expect(alert.getByText(/Couldn't load Plan progress/)).toBeTruthy();
  expect(screen.getByText("Some results couldn't be loaded.")).toBeTruthy();
  next.focus();
  await user.keyboard("{Enter}");
  expect(document.activeElement).toBe(next);
  expect(alert.getByText(/Couldn't search Documents/)).toBeTruthy();
  await user.click(alert.getByRole("button", { name: "Details" }));
  expect(await screen.findByText("private search cause")).toBeTruthy();
  await user.keyboard("{Escape}");
  failSearch = false;
  await user.click(alert.getByRole("button", { name: "Retry" }));
  expect(
    await screen.findByText("No tickets or destinations found."),
  ).toBeTruthy();
  expect(alert.queryByRole("button", { name: /Next error/ })).toBeNull();
  expect(alert.getByText(/Couldn't load Plan progress/)).toBeTruthy();
  expect(document.activeElement).toBe(input);

  expect(screen.queryByText(/private Plan cause/)).toBeNull();
  expect(
    alert.getByText(
      "Nothing was changed. Try again, or open Details to see why.",
    ),
  ).toBeTruthy();
  await user.tab();
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Clear search" }),
  );
  await user.tab();
  expect(document.activeElement).toBe(
    alert.getByRole("button", { name: "Retry" }),
  );
  await user.tab();
  expect(document.activeElement).toBe(
    alert.getByRole("button", { name: "Details" }),
  );
  await user.keyboard("{Enter}");
  const details = await screen.findByRole("dialog", {
    name: "Failure details",
  });
  await user.click(
    within(details).getByRole("button", { name: "Copy details" }),
  );
  expect(await navigator.clipboard.readText()).toBe("private Plan cause");
  await user.keyboard("{Escape}");
  await waitFor(() =>
    expect(document.activeElement).toBe(
      alert.getByRole("button", { name: "Details" }),
    ),
  );
  expect(input).toHaveProperty("value", "unmatched title");
});

test("palette keeps Plan details focused when a ticket search retry fails", async ({
  onTestFinished,
}) => {
  const user = userEvent.setup();
  const token = vi.spyOn(bridge.token, "next").mockReturnValue(0);
  onTestFinished(() => token.mockRestore());
  let retry = false;
  let rejectRetry: ((reason: Error) => void) | undefined;
  bridge.invoke.mockImplementation((command: string, args) => {
    if (command === "list_plans")
      return [{ id: "p1", name: "Launch", archived: false }];
    if (command === "active_plan_counts") throw new Error("private Plan cause");
    if (command === "search_tickets") {
      if (!retry) throw new Error("ticket search failed");
      return new Promise((_, reject) => {
        rejectRetry = reject;
      });
    }
    return bridgeDefault(command, args);
  });
  render(<App />);
  await screen.findByRole("button", { name: "Launch" });
  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  const input = await screen.findByRole("combobox", {
    name: "Search tickets and destinations",
  });
  await screen.findByText(/Couldn't load Plan progress/);
  fireEvent.change(input, { target: { value: "unmatched title" } });
  const alert = within(screen.getByRole("alert"));
  await user.click(await alert.findByRole("button", { name: /Next error/ }));
  expect(alert.getByText(/Couldn't search tickets/)).toBeTruthy();
  retry = true;
  await user.click(alert.getByRole("button", { name: "Retry" }));
  await user.click(alert.getByRole("button", { name: "Details" }));
  const copy = await screen.findByRole("button", { name: "Copy details" });
  copy.focus();
  await vi.waitFor(() => expect(rejectRetry).toBeTypeOf("function"));
  await act(async () => rejectRetry?.(new Error("ticket search failed again")));

  const next = await alert.findByRole("button", { name: /Next error/ });
  expect(alert.getByText(/Couldn't load Plan progress/)).toBeTruthy();
  expect(screen.getByText("private Plan cause")).toBeTruthy();
  expect(document.activeElement).toBe(copy);
  await user.keyboard("{Escape}");
  await user.click(next);
  expect(alert.getByText(/Couldn't search tickets/)).toBeTruthy();
});

test("footer destinations share their registered go-to sequences", async () => {
  bridge.invoke.mockImplementation((command: string) =>
    command === "list_trash" ? [] : bridgeDefault(command),
  );
  render(<App />);
  await screen.findByRole("button", { name: "Search or jump to…" });
  fireEvent.keyDown(document.body, { key: "g" });
  fireEvent.keyDown(document.body, { key: "s" });
  expect(
    await screen.findByRole("navigation", { name: "Settings sections" }),
  ).toBeTruthy();
  fireEvent.keyDown(document.body, { key: "g" });
  fireEvent.keyDown(document.body, { key: "x" });
  expect(await screen.findByRole("heading", { name: "Trash" })).toBeTruthy();
});

test("palette keeps New ticket and Capture reachable after removing the create menu", async () => {
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  fireEvent.click(
    await screen.findByRole("button", { name: "Search or jump to…" }),
  );
  expect(
    await screen.findByRole("option", { name: /New Document/ }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("option", { name: /^New ticket/ }));
  const dialog = await screen.findByRole("dialog", { name: "New ticket" });
  await vi.waitFor(() =>
    expect(document.activeElement).toBe(
      within(dialog).getByRole("textbox", { name: "Title" }),
    ),
  );
});

test("ledger uses the existing page update in Detailed and clears checkbox selection with Escape", async () => {
  const summary = {
    activity_id: "update-1",
    brief: { text: "Kept the drop slot until save", truncated: false },
    editing_agent: "codex",
    reported_at: "2026-11-15T00:00:00Z",
    updated_at: "2026-11-15T00:00:00Z",
    supporting_document_id: null,
  };
  bridge.invoke.mockImplementation((command: string, args: unknown) => {
    if (command === "find_tickets")
      return [bulkTicket(1, { progress_summary: summary })];
    if (command === "count_tickets")
      return {
        total: 1,
        todo: 1,
        in_progress: 0,
        in_review: 0,
        done: 0,
        canceled: 0,
        duplicate: 0,
      };
    return bridgeDefault(command, args as undefined);
  });
  render(<App />);
  const row = await screen.findByRole("button", { name: /First/ });
  const pane = row.closest("section")!;
  expect(within(pane).queryByRole("button", { name: "Refresh" })).toBeNull();
  expect(
    within(pane).queryByRole("button", { name: "Search tickets" }),
  ).toBeNull();
  expect(within(row).queryByText("Ready")).toBeNull();
  fireEvent.click(within(pane).getByRole("button", { name: /^Display/ }));
  fireEvent.click(await screen.findByRole("radio", { name: "Detailed" }));
  expect(await screen.findByText("Kept the drop slot until save")).toBeTruthy();
  expect(
    bridge.invoke.mock.calls.filter(([command]) => command === "latest_update"),
  ).toHaveLength(0);
  fireEvent.keyDown(screen.getByRole("radio", { name: "Detailed" }), {
    key: "Escape",
  });
  const checkbox = screen.getByRole("checkbox", { name: "Select T-KQ1" });
  fireEvent.click(checkbox);
  checkbox.focus();
  fireEvent.keyDown(checkbox, { key: "Escape" });
  expect((checkbox as HTMLInputElement).checked).toBe(false);
});

test("Inbox shares Needs you counts with the sidebar and keeps E/H on the opened entry", async () => {
  const due = "2020-01-01T00:00:00Z";
  const ticket = bulkTicket(1, { status: "In review" });
  let read = false;
  await renderBulk({
    find_tickets: () => [ticket],
    show_ticket: () => ticket,
    reminder: () => due,
    sidebar_counts: () => ({
      unread_inbox: read ? 0 : 1,
      total: 1,
      ready: 0,
      in_progress: 0,
    }),
    inbox_attention: () => ({
      entries: [
        {
          id: 71,
          reference: "T-KQ1",
          title: "First",
          kind: "reminder",
          from_value: "",
          to_value: due,
          timestamp: new Date().toISOString(),
          read,
          editing_agent: null,
        },
      ],
      reviews: [],
      reminders: [{ reference: "T-KQ1", due_at: due }],
    }),
    set_inbox_read: ({ read: next }: { read: boolean }) => {
      read = next;
    },
  });
  const inbox = screen.getByRole("button", {
    name: "Inbox, 1 needs you",
  });
  expect(inbox.querySelector('[data-tone="attention"]')).toBeTruthy();
  fireEvent.click(inbox);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const row = screen.getByRole("button", {
    name: /T-KQ1.*First.*Your reminder/,
  });
  fireEvent.click(row);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(document.activeElement).toBe(row);
  fireEvent.keyDown(row, { key: "e" });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(read).toBe(false);
  expect(
    screen.getByRole("button", { name: "Inbox, 1 needs you" }),
  ).toBeTruthy();
  fireEvent.keyDown(row, { key: "h" });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByText("Snooze until")).toBeTruthy();
  expect(screen.queryByRole("dialog", { name: /command/i })).toBeNull();
});

test.each([
  [
    "Status: Todo",
    "Status",
    "Done",
    "change_ticket",
    { patch: { status: "Done" } },
  ],
  [
    "Project",
    "Project",
    "Next project",
    "change_tickets",
    {
      request: {
        tickets: ["T-FV1"],
        to: { kind: "project", id: "project-next" },
      },
    },
  ],
  ["Plan", "Plan", "Next Plan", "set_plan", { plan: "plan-next" }],
  ["Tags", "Tags", "polish", "add_tag", { tag: "polish" }],
  ["Reminder", "Reminder", "Tomorrow", "set_reminder", {}],
])(
  "the context line’s %s action opens the shared %s drill-in and mutation",
  async (chip, scope, label, command, expected) => {
    const current = bulkTicket(1, {
      reference: "T-FV1",
      title: "Document target",
    });
    bridge.invoke.mockImplementation((name: string, args?: object) => {
      if (name === "find_tickets") return [current];
      if (name === "change_tickets")
        return {
          kind: "applied",
          change: "project-move",
          tickets: [{ ...current, project_id: "project-next" }],
        };
      if (
        ["show_ticket", "change_ticket", "set_plan", "add_tag"].includes(name)
      )
        return current;
      if (name === "set_reminder") return null;
      if (name === "list_projects")
        return [
          {
            id: "project-next",
            name: "Next project",
            path: "/next",
            paths: ["/next"],
          },
        ];
      if (name === "list_plans")
        return [
          { id: "plan-next", name: "Next Plan", archived: false, purpose: "" },
        ];
      if (name === "search_tags") return ["polish"];
      return bridgeDefault(name, args);
    });
    render(<App />);
    fireEvent.click(
      await screen.findByRole("button", { name: /Document target/ }),
    );
    if (scope === "Status") {
      fireEvent.click(await screen.findByRole("button", { name: chip }));
    } else {
      fireEvent.keyDown(
        await screen.findByRole("button", { name: "Add ticket property" }),
        { key: "ArrowDown" },
      );
      fireEvent.click(await screen.findByRole("menuitem", { name: chip }));
    }
    const choices = await screen.findByText(`${scope} of T-FV1`);
    expect(choices.closest('[data-slot="popover-content"]')).toBeTruthy();
    expect(screen.queryByRole("dialog", { name: "Go anywhere" })).toBeNull();
    const option = await screen.findByRole("option", {
      name: new RegExp(`^${label}`),
    });
    await vi.waitFor(() =>
      expect(option.getAttribute("aria-disabled")).not.toBe("true"),
    );
    fireEvent.click(option);
    await vi.waitFor(() =>
      expect(bridge.invoke).toHaveBeenCalledWith(
        command,
        expect.objectContaining(
          command === "change_tickets"
            ? { requestId: expect.any(String), ...expected }
            : { reference: "T-FV1", ...expected },
        ),
      ),
    );
    expect(await screen.findByRole("button", { name: "Undo" })).toBeTruthy();
  },
);

test("a read-only workspace disables description editing from the button and E", async () => {
  paletteTickets();
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /Open Ticket/ }));
  const edit = await screen.findByRole("button", {
    name: "Add a description",
  });
  act(() => reportWorkspaceFailure("workspace_read_only", "Read only"));
  expect(edit.hasAttribute("disabled")).toBe(true);
  fireEvent.keyDown(document.body, { key: "e" });
  expect(screen.queryByRole("button", { name: "Done editing" })).toBeNull();
  expect(
    screen.getByRole("textbox", { name: "Title" }).hasAttribute("disabled"),
  ).toBe(true);
});

test("J and K swap the open document and Escape returns focus to its navigator row", async () => {
  paletteTickets();
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /Open Ticket/ }));
  await screen.findByRole("textbox", { name: "Title" });
  const reference = document.getElementById("detail-heading")!;
  reference.focus();
  fireEvent.keyDown(reference, { key: "j" });
  await vi.waitFor(() =>
    expect(document.getElementById("detail-heading")?.textContent).toBe(
      "T-KQ2",
    ),
  );
  fireEvent.keyDown(document.getElementById("detail-heading")!, {
    key: "Escape",
  });
  await vi.waitFor(() =>
    expect(document.activeElement?.getAttribute("data-ticket-reference")).toBe(
      "T-KQ2",
    ),
  );
});

test.each(["All tickets", "Plan"])(
  "%s keeps a narrow unselected list in the 36px ledger and a Plan beside its ticket uses the 52px navigator",
  async (view) => {
    viewportState.ticketListWidth = 480;
    const ticket = bulkTicket(1, {
      title: "Narrow list row",
      plan_id: "narrow-plan",
      tags: ["narrow"],
    });
    const plan = { id: "narrow-plan", name: "Narrow Plan", archived: false };
    bridge.invoke.mockImplementation((command: string, args?: object) => {
      if (command === "find_tickets") return [ticket];
      if (command === "show_ticket") return ticket;
      if (command === "list_plans") return [plan];
      if (command === "show_plan")
        return { plan, members: [ticket], counts: counted({ todo: 1 }) };
      if (command === "count_tickets") return counted({ todo: 1 });
      return bridgeDefault(command, args);
    });
    render(<App />);
    if (view === "Plan") {
      fireEvent.click(
        await screen.findByRole("button", { name: /^Narrow Plan/ }),
      );
      fireEvent.click(await screen.findByRole("radio", { name: "List" }));
    }
    const row = await screen.findByRole("button", { name: /Narrow list row/ });
    const caption = () =>
      row.closest("li")?.querySelector(".ticket-navigator-caption");
    expect(row.closest("li")?.getAttribute("data-variant")).toBe("ledger");
    expect(within(row).getByText("T-KQ1")).toBeTruthy();
    expect(within(row).queryByText("narrow")).toBeNull();
    expect(caption()).toBeNull();

    fireEvent.click(row);
    await screen.findByRole("textbox", { name: "Title" });
    // A list beside its reader keeps the one-line rows; a Plan's takes two.
    const beside = view === "Plan" ? "navigator" : "ledger";
    expect(row.closest("li")?.getAttribute("data-variant")).toBe(beside);
    expect(within(row).getByText("T-KQ1")).toBeTruthy();
    expect(Boolean(caption())).toBe(view === "Plan");
    expect(within(row).queryByText("narrow")).toBeNull();
    expect(row.querySelector(".ticket-row-state")?.textContent ?? "").toBe("");

    if (view === "Plan") {
      fireEvent.click(screen.getByRole("button", { name: "Close T-KQ1" }));
      await vi.waitFor(() =>
        expect(row.closest("li")?.getAttribute("data-variant")).toBe("ledger"),
      );
      expect(caption()).toBeNull();
    } else {
      fireEvent.keyDown(document.getElementById("detail-heading")!, {
        key: "Escape",
      });
      await vi.waitFor(() =>
        expect(row.closest("li")?.getAttribute("data-variant")).toBe("ledger"),
      );
      expect(caption()).toBeNull();
      expect(document.activeElement).toBe(row);
    }
  },
);

test("a compact ticket row reports both PR reasons and opens from the keyboard", async ({
  onTestFinished,
}) => {
  const previousToken = bridge.token.next;
  bridge.token.next = () => 0;
  const listeners = new Set<() => void>();
  const subscription = vi
    .spyOn(pullRequestApi, "listenForPullRequestObservations")
    .mockImplementation(async (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    });
  onTestFinished(() => {
    subscription.mockRestore();
    bridge.token.next = previousToken;
  });
  viewportState.ticketListWidth = 480;
  const tickets = [
    bulkTicket(1, { title: "Failed and reviewed", tags: ["backend"] }),
    bulkTicket(2, { title: "No PR attention" }),
  ];
  const expires = new Date(Date.now() + 60_000).toISOString();
  const reason =
    "Checks failed on 1 pull request. Changes requested on 2 pull requests.";
  let settled = false;
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "find_tickets") return tickets;
    if (command === "show_ticket") return tickets[0];
    if (command === "ticket_pull_request_attention") {
      expect(args).toEqual({ references: ["T-KQ1", "T-KQ2"] });
      if (settled) return [];
      return [
        {
          reference: "T-KQ1",
          checks_failed_until: [expires],
          changes_requested_until: [expires, expires],
        },
      ];
    }
    return bridgeDefault(command, args);
  });
  render(<App />);
  const affected = await screen.findByRole("button", {
    name: /Failed and reviewed/,
    description: reason,
  });
  const clear = screen.getByRole("button", { name: /No PR attention/ });
  expect(affected.closest("li")?.getAttribute("data-variant")).toBe("ledger");
  expect(within(affected).getByText("Checks failed")).toBeTruthy();
  expect(within(affected).queryByText("Changes requested")).toBeNull();
  expect(within(clear).queryByText("Checks failed")).toBeNull();
  affected.focus();
  fireEvent.keyDown(affected, { key: "j" });
  expect(document.activeElement).toBe(clear);
  fireEvent.keyDown(clear, { key: "ArrowUp" });
  expect(document.activeElement).toBe(affected);
  fireEvent.keyDown(affected, { key: "Enter" });
  await screen.findByRole("textbox", { name: "Title" });
  expect(affected.closest("li")?.getAttribute("data-variant")).toBe("ledger");
  expect(
    screen.getByRole("button", {
      name: /Failed and reviewed/,
      description: reason,
      pressed: true,
    }),
  ).toBe(affected);

  settled = true;
  act(() => listeners.forEach((listener) => listener()));
  await waitFor(() => {
    expect(within(affected).queryByText("Checks failed")).toBeNull();
  });
});

test("a property drill-in highlights its current clearing value instead of the first project", async () => {
  const current = bulkTicket(1, {
    reference: "T-FV1",
    title: "Current project",
  });
  bridge.invoke.mockImplementation((name: string, args?: object) => {
    if (name === "find_tickets") return [current];
    if (name === "show_ticket") return current;
    if (name === "list_projects")
      return [
        {
          id: "project-next",
          name: "Next project",
          path: "/next",
          paths: ["/next"],
        },
      ];
    return bridgeDefault(name, args);
  });
  render(<App />);
  fireEvent.click(
    await screen.findByRole("button", { name: /Current project/ }),
  );
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "Add ticket property" }),
    { key: "ArrowDown" },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Project" }));
  const clear = await screen.findByRole("option", { name: "No project" });
  await vi.waitFor(() =>
    expect(clear.getAttribute("aria-selected")).toBe("true"),
  );
});

test("sticky ledger keeps palette mutations in place until J leaves, then targets the newly focused ticket", async () => {
  let tickets = [
    bulkTicket(1, { title: "Sticky target", status: "In progress" }),
    bulkTicket(2, { title: "Next target", status: "In review" }),
    bulkTicket(3, { title: "Last target", status: "Todo" }),
  ];
  bridge.invoke.mockImplementation(
    (
      command: string,
      args?: {
        reference?: string;
        patch?: { status?: string };
      },
    ) => {
      if (command === "find_tickets") return tickets;
      if (command === "show_ticket")
        return tickets.find((ticket) => ticket.reference === args?.reference);
      if (command === "count_tickets")
        return counted({ in_progress: 1, in_review: 1, todo: 1 });
      if (command === "change_ticket") {
        tickets = tickets.map((ticket) =>
          ticket.reference === args?.reference
            ? { ...ticket, status: args?.patch?.status ?? ticket.status }
            : ticket,
        );
        return tickets.find((ticket) => ticket.reference === args?.reference);
      }
      return bridgeDefault(command);
    },
  );
  render(<App />);
  const target = await screen.findByRole("button", { name: /Sticky target/ });
  const list = target.closest("ul")!;
  const order = () =>
    Array.from(list.querySelectorAll(".ticket-row")).map((row) =>
      row.getAttribute("data-ticket-reference"),
    );
  const changeStatus = async (row: HTMLElement, key: string) => {
    fireEvent.keyDown(row, { key: "s" });
    const input = await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    });
    fireEvent.keyDown(input, { key });
    await vi.waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  };
  act(() => target.focus());
  await changeStatus(target, "3");
  expect(target.getAttribute("data-status")).toBe("In review");
  expect(order()).toEqual(["T-KQ1", "T-KQ2", "T-KQ3"]);
  expect(list.querySelector("li")?.getAttribute("data-status")).toBe(
    "In progress",
  );
  act(() => target.focus());
  await changeStatus(target, "4");
  expect(target.getAttribute("data-status")).toBe("Done");
  expect(order()).toEqual(["T-KQ1", "T-KQ2", "T-KQ3"]);
  act(() => target.focus());
  vi.useFakeTimers();
  await act(async () => {
    await vi.advanceTimersByTimeAsync(4000);
  });
  expect(document.activeElement).toBe(target);
  act(() => target.blur());
  expect(document.activeElement).toBe(document.body);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(4000);
  });
  expect(order()).toEqual(["T-KQ1", "T-KQ2", "T-KQ3"]);
  act(() => target.focus());
  vi.useRealTimers();
  fireEvent.keyDown(target, { key: "j" });
  const next = screen.getByRole("button", { name: /Next target/ });
  expect(document.activeElement).toBe(next);
  expect(order()).toEqual(["T-KQ2", "T-KQ3", "T-KQ1"]);
  expect(list.querySelector("li")?.getAttribute("data-status")).toBe(
    "In review",
  );
  expect(target.closest("li")?.getAttribute("data-arrival-fill")).toBe("true");
  await changeStatus(next, "4");
  expect(bridge.invoke).toHaveBeenCalledWith(
    "change_ticket",
    expect.objectContaining({ reference: "T-KQ2", patch: { status: "Done" } }),
  );
});

test.each([false, true])(
  "sticky navigator defers live changes while hovered and releases after idle (reduced motion %s)",
  async (reducedMotion) => {
    let tickets = [bulkTicket(1), bulkTicket(2, { status: "In progress" })];
    await renderBulk({
      find_tickets: () => tickets,
      show_ticket: ({ reference }: { reference: string }) =>
        tickets.find((ticket) => ticket.reference === reference),
      count_tickets: counted({ todo: 1, in_progress: 1 }),
    });
    const row = screen.getByRole("button", { name: /First/ });
    fireEvent.click(row);
    await act(async () => {});
    fireEvent.pointerEnter(row.closest("li")!);
    tickets = [{ ...tickets[0]!, status: "Done" }, tickets[1]!];
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000);
    });
    expect(screen.getByRole("heading", { name: "Todo" })).toBeTruthy();
    expect(row.getAttribute("data-status")).toBe("Done");
    await act(async () => {
      await vi.advanceTimersByTimeAsync(4000);
    });
    expect(screen.getByRole("heading", { name: "Todo" })).toBeTruthy();
    viewportState.narrowViewport = reducedMotion;
    fireEvent.pointerLeave(row.closest("li")!);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(4000);
    });
    expect(screen.getByRole("heading", { name: "Todo" })).toBeTruthy();
    fireEvent.click(screen.getByRole("heading", { name: "All tickets" }));
    expect(screen.queryByRole("heading", { name: "Todo" })).toBeNull();
    expect(screen.getByRole("heading", { name: "Done" })).toBeTruthy();
    expect(row.closest("li")?.getAttribute("data-arrival-fill")).toBe("true");
    if (reducedMotion) {
      await act(async () => {
        await vi.advanceTimersByTimeAsync(0);
      });
      expect(row.closest("li")?.hasAttribute("data-arrival-fill")).toBe(false);
    }
  },
);

test.each(["project", "Plan"])(
  "sticky Plan list retains a row removed by a saved %s change until leaving it",
  async (property) => {
    let current: Omit<
      ReturnType<typeof bulkTicket>,
      "project_id" | "plan_id"
    > & { project_id: string | null; plan_id: string | null } = bulkTicket(1, {
      project_id: "project-old",
      plan_id: "plan-old",
    });
    let included = true;
    const plan = {
      id: "plan-old",
      name: "Sticky Plan",
      archived: false,
      purpose: "Keep reading",
    };
    bridge.invoke.mockImplementation(
      (
        command: string,
        args?: {
          reference?: string;
          request?: { to: { id: string | null } };
          plan?: string;
        },
      ) => {
        if (command === "find_tickets") return included ? [current] : [];
        if (command === "show_ticket") return current;
        if (command === "list_plans")
          return [plan, { ...plan, id: "plan-next", name: "Next Plan" }];
        if (command === "show_plan")
          return { plan, members: [current], counts: counted({ todo: 1 }) };
        if (command === "list_projects")
          return [
            {
              id: "project-old",
              name: "Old project",
              paths: ["/old"],
              path: "/old",
            },
            {
              id: "project-next",
              name: "Next project",
              paths: ["/next"],
              path: "/next",
            },
          ];
        if (command === "count_tickets")
          return counted({ todo: included ? 1 : 0 });
        if (command === "change_tickets") {
          current = { ...current, project_id: args?.request?.to.id ?? null };
          included = false;
          return {
            kind: "applied",
            change: "project-move",
            tickets: [current],
          };
        }
        if (command === "set_plan") {
          current = { ...current, plan_id: args?.plan ?? null };
          included = false;
          return current;
        }
        return bridgeDefault(command);
      },
    );
    render(<App />);
    fireEvent.click(
      await screen.findByRole("button", { name: /^Sticky Plan/ }),
    );
    fireEvent.click(await screen.findByRole("radio", { name: "List" }));
    const row = await screen.findByRole("button", { name: /First/ });
    row.focus();
    fireEvent.click(row);
    await screen.findByRole("textbox", { name: "Title" });
    row.focus();
    fireEvent.keyDown(row, { key: property === "project" ? "p" : "l" });
    const next = await screen.findByRole("option", {
      name: property === "project" ? /^Next project/ : /^Next Plan/,
    });
    fireEvent.click(next);
    await vi.waitFor(() => expect(included).toBe(false));
    await vi.waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(screen.getByRole("button", { name: /First/ })).toBe(row);
    expect(row.getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(screen.getByRole("button", { name: "Close T-KQ1" }));
    fireEvent.click(screen.getByRole("heading", { name: "Todo" }));
    await vi.waitFor(() =>
      expect(screen.queryByRole("button", { name: /First/ })).toBeNull(),
    );
  },
);

test("checked rows keep their live-update positions through idle until selection is cleared", async () => {
  let tickets = [bulkTicket(1), bulkTicket(2, { status: "In progress" })];
  await renderBulk({
    find_tickets: () => tickets,
    count_tickets: counted({ todo: 1, in_progress: 1 }),
  });
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  tickets = [{ ...tickets[0]!, status: "Done" }, tickets[1]!];
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(screen.getByRole("heading", { name: "Todo" })).toBeTruthy();
  expect(
    screen.getByRole("button", { name: /First/ }).getAttribute("data-status"),
  ).toBe("Done");
  await act(async () => {
    await vi.advanceTimersByTimeAsync(3000);
  });
  expect(screen.getByRole("heading", { name: "Todo" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Clear selection" }));
  expect(screen.queryByRole("heading", { name: "Todo" })).toBeNull();
  expect(screen.getByRole("heading", { name: "Done" })).toBeTruthy();
});

test("T-UB728: Escape while TicketEditor is active and focus is on #detail-heading exits TicketEditor without closing the ticket", async () => {
  const current = bulkTicket(1, {
    reference: "T-FV1",
    title: "Editable ticket",
    body: "Body prose",
  });
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "find_tickets") return [current];
    if (command === "show_ticket") return current;
    return bridgeDefault(command);
  });
  render(<App />);
  fireEvent.click(
    await screen.findByRole("button", { name: /Editable ticket/ }),
  );
  await screen.findByRole("textbox", { name: "Title" });

  fireEvent.click(
    await screen.findByRole("group", { name: "Read description" }),
  );
  await screen.findByRole("button", { name: "Done editing" });
  const heading = document.getElementById("detail-heading")!;
  heading.focus();
  fireEvent.keyDown(heading, { key: "Escape" });

  await vi.waitFor(() =>
    expect(screen.queryByRole("button", { name: "Done editing" })).toBeNull(),
  );
  // Ticket remains open after exiting editor!
  expect(screen.getByRole("textbox", { name: "Title" })).toBeTruthy();

  // Second Escape (now in reading mode) closes the ticket cleanly.
  heading.focus();
  fireEvent.keyDown(heading, { key: "Escape" });
  await vi.waitFor(() =>
    expect(screen.queryByRole("textbox", { name: "Title" })).toBeNull(),
  );
});

test("T-UB732: rapid overlay Escape -> P opens Project palette even while a closing dialog or popover is still in its 150ms exit transition", async () => {
  const { finishExit, restore } = dialogAnimationSignals([
    "dialog-content",
    "dialog-overlay",
    "popover-content",
  ]);

  try {
    const current = bulkTicket(1, {
      reference: "T-FV1",
      title: "Rapid shortcut target",
    });
    bridge.invoke.mockImplementation((command: string) => {
      if (command === "find_tickets") return [current];
      if (command === "show_ticket") return current;
      return bridgeDefault(command);
    });
    render(<App />);
    const row = await screen.findByRole("button", {
      name: /Rapid shortcut target/,
    });
    fireEvent.click(row);
    await screen.findByRole("textbox", { name: "Title" });

    // 1. Closing dialog (Create ticket C -> Escape) must not block pressing P during exit transition.
    fireEvent.keyDown(document.body, { key: "c" });
    const createDialog = await screen.findByRole("dialog", {
      name: /New ticket/i,
    });
    expect(createDialog.getAttribute("data-state")).toBe("open");
    expect(createDialog.contains(document.activeElement)).toBe(true);
    fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    await waitFor(() =>
      expect(createDialog.getAttribute("data-state")).toBe("closed"),
    );
    expect(createDialog.isConnected).toBe(true);

    fireEvent.keyDown(document.activeElement!, { key: "p" });
    expect(await screen.findByText("Project of T-FV1")).toBeTruthy();

    finishExit(createDialog);
    await waitFor(() => expect(createDialog.isConnected).toBe(false));

    // Dismiss Project palette and finish its exit animation.
    const paletteInput = await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    });
    const projectDialog = paletteInput.closest('[role="dialog"]')!;
    fireEvent.keyDown(paletteInput, { key: "Escape" });
    await waitFor(() =>
      expect(projectDialog.getAttribute("data-state")).toBe("closed"),
    );
    finishExit(projectDialog);
    await waitFor(() => expect(projectDialog.isConnected).toBe(false));

    // 2. Closing popover (Status chip -> Escape) must not block pressing P during exit transition.
    fireEvent.click(
      await screen.findByRole("button", { name: "Status: Todo" }),
    );
    const statusChoices = await screen.findByText("Status of T-FV1");
    const popover = statusChoices.closest('[data-slot="popover-content"]')!;
    expect(popover.getAttribute("data-state")).toBe("open");
    await waitFor(() =>
      expect(popover.contains(document.activeElement)).toBe(true),
    );
    expect(document.activeElement).toBeInstanceOf(HTMLInputElement);

    fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    await waitFor(() =>
      expect(popover.getAttribute("data-state")).toBe("closed"),
    );
    expect(popover.isConnected).toBe(true);

    fireEvent.keyDown(document.activeElement!, { key: "p" });
    expect(await screen.findByText("Project of T-FV1")).toBeTruthy();

    finishExit(popover);
    await waitFor(() => expect(popover.isConnected).toBe(false));

    // 3. Reopening CommandPalette during its own closing exit transition (S -> Escape -> P) updates scope cleanly.
    const nextInput = await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    });
    const nextDialog = nextInput.closest('[role="dialog"]')!;
    fireEvent.keyDown(nextInput, { key: "Escape" });
    await waitFor(() =>
      expect(nextDialog.getAttribute("data-state")).toBe("closed"),
    );
    finishExit(nextDialog);
    await waitFor(() => expect(nextDialog.isConnected).toBe(false));

    const heading = document.getElementById("detail-heading")!;
    heading.focus();
    fireEvent.keyDown(heading, { key: "s" });
    expect(await screen.findByText("Status of T-FV1")).toBeTruthy();
    const statusInput = await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    });
    expect(document.activeElement).toBe(statusInput);
    const statusDialog = statusInput.closest('[role="dialog"]')!;
    fireEvent.keyDown(statusInput, { key: "Escape" });
    await waitFor(() =>
      expect(statusDialog.getAttribute("data-state")).toBe("closed"),
    );
    expect(statusDialog.isConnected).toBe(true);
    expect(document.activeElement).toBe(heading);
    fireEvent.keyDown(document.activeElement!, { key: "p" });
    expect(await screen.findByText("Project of T-FV1")).toBeTruthy();
    expect(document.activeElement).toBe(statusInput);
  } finally {
    restore();
  }
});

test("a failed file search says so and can be run again", async () => {
  let attempts = 0;
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "search_files") {
      attempts += 1;
      return Promise.reject(new Error("index is busy"));
    }
    return bridgeDefault(command, args);
  });
  render(<App />);
  fireEvent.click(
    await screen.findByRole("button", { name: "Search or jump to…" }),
  );
  fireEvent.change(
    await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    }),
    { target: { value: "receipt" } },
  );
  fireEvent.click(await screen.findByRole("button", { name: "Retry" }));
  await waitFor(() => expect(attempts).toBe(2));
});
