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
const pageDraws = vi.hoisted(() => ({
  tickets: 0,
  projects: 0,
  documents: 0,
}));
vi.mock("@/features/tickets/TicketWorkspaceView", async (original) => {
  const real =
    await original<typeof import("@/features/tickets/TicketWorkspaceView")>();
  return {
    ...real,
    TicketWorkspaceView: (
      props: Parameters<typeof real.TicketWorkspaceView>[0],
    ) => {
      pageDraws.tickets += 1;
      return real.TicketWorkspaceView(props);
    },
  };
});
vi.mock("@/features/projects/Projects", async (original) => {
  const real = await original<typeof import("@/features/projects/Projects")>();
  return {
    ...real,
    Projects: (props: Parameters<typeof real.Projects>[0]) => {
      pageDraws.projects += 1;
      return real.Projects(props);
    },
  };
});
vi.mock("@/features/documents/Documents", async (original) => {
  const real =
    await original<typeof import("@/features/documents/Documents")>();
  return {
    ...real,
    Documents: (props: Parameters<typeof real.Documents>[0]) => {
      pageDraws.documents += 1;
      return real.Documents(props);
    },
  };
});
vi.mock(
  "@/components/layout/launch",
  async () => (await import("./app-test-mocks")).launchMock,
);
vi.mock(
  "@uiw/react-codemirror",
  async () => (await import("./app-test-mocks")).codeMirrorMock,
);

import { Profiler } from "react";
import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { expect, onTestFinished, test } from "vitest";
import userEvent from "@testing-library/user-event";
import { App } from "@/app/App";
import * as changeSignals from "@/lib/workspace-reads/change-signal";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import {
  attachmentBrowseFixture,
  bridgeDefault,
  mockFileViewReads,
  registeredFileAvailability,
} from "@/test/bridge-defaults";
import { planFlowFixture } from "@/test/plan-work-fixture";
import {
  altBack,
  altForward,
  bridge,
  bulkTicket,
  counted,
  findChatContextTrigger,
  setupWorkspaceGraph,
  openChatContext,
  openLinkedTicketFromHeader,
  projectForRemote,
  setupAppTestLifecycle,
  tagVocabularyFixture,
  viewportState,
  filesShown,
  openFiles,
} from "./app-test-harness";
import { watchPlanHeaderWidth } from "@/test/narrow-plan-header";
import { createComponentDrawCounter } from "@/test/component-draws";

setupAppTestLifecycle();

test("a Project keeps its tag filter and open ticket across a visit to the Inbox", async () => {
  const user = userEvent.setup();
  const project = { ...projectForRemote, id: "project-a", name: "Place repo" };
  const tickets = [
    bulkTicket(1, {
      title: "Kept row",
      tags: ["board"],
      project_id: project.id,
    }),
    bulkTicket(2, { title: "Other row", tags: [], project_id: project.id }),
  ];
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "list_projects") return [project];
    if (command === "ticket_tag_vocabulary")
      return tagVocabularyFixture("board");
    if (command === "find_tickets") {
      const { tag_ids = [] } = (args as { filter: { tag_ids?: string[] } })
        .filter;
      return tag_ids.length ? tickets.slice(0, 1) : tickets;
    }
    if (command === "show_ticket")
      return tickets.find(
        ({ reference }) =>
          reference === (args as { reference: string }).reference,
      );
    return bridgeDefault(command, args);
  });
  render(<App />);
  const sidebar = within(
    await screen.findByRole("navigation", { name: "Project scopes" }),
  );
  await user.click(await sidebar.findByRole("button", { name: "Place repo" }));
  await user.click(await screen.findByRole("button", { name: "Filters" }));
  await user.click(await screen.findByRole("menuitem", { name: /^Tags/ }));
  await user.click(
    await screen.findByRole("menuitemcheckbox", { name: "board" }),
  );
  await user.keyboard("{Escape}{Escape}");
  expect(await screen.findByLabelText("Active filters")).toBeTruthy();
  await user.click(await screen.findByRole("button", { name: /Kept row/ }));
  expect(await screen.findByRole("heading", { name: "T-KQ1" })).toBeTruthy();

  await user.click(screen.getByRole("button", { name: /^Inbox/ }));
  expect(await screen.findByRole("heading", { name: "Inbox" })).toBeTruthy();
  await user.click(await sidebar.findByRole("button", { name: "Place repo" }));

  expect(await screen.findByLabelText("Active filters")).toBeTruthy();
  expect(screen.getByLabelText("Active filters").textContent).toContain(
    "board",
  );
  expect(await screen.findByRole("heading", { name: "T-KQ1" })).toBeTruthy();
});

test("each Project keeps its own place, and a ticket trashed meanwhile drops out of it", async () => {
  const user = userEvent.setup();
  const projectA = { ...projectForRemote, id: "project-a", name: "Place A" };
  const projectB = { ...projectForRemote, id: "project-b", name: "Place B" };
  let trashed = false;
  const tickets = [
    bulkTicket(1, {
      title: "Kept row",
      tags: ["board"],
      project_id: "project-a",
    }),
    bulkTicket(2, { title: "B row", project_id: "project-b" }),
  ];
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "list_projects") return [projectA, projectB];
    if (command === "ticket_tag_vocabulary")
      return tagVocabularyFixture("board");
    if (command === "find_tickets") {
      const { project, tag_ids = [] } = (
        args as { filter: { project: string | null; tag_ids?: string[] } }
      ).filter;
      return tickets.filter(
        (ticket) =>
          ticket.project_id === project &&
          tag_ids.every((id) => ticket.tags.includes(id)),
      );
    }
    if (command === "show_ticket") {
      const { reference } = args as { reference: string };
      const ticket = tickets.find((item) => item.reference === reference);
      return ticket && { ...ticket, trashed: trashed && reference === "T-KQ1" };
    }
    return bridgeDefault(command, args);
  });
  render(<App />);
  const sidebar = within(
    await screen.findByRole("navigation", { name: "Project scopes" }),
  );
  await user.click(await sidebar.findByRole("button", { name: "Place A" }));
  await user.click(await screen.findByRole("button", { name: "Filters" }));
  await user.click(await screen.findByRole("menuitem", { name: /^Tags/ }));
  await user.click(
    await screen.findByRole("menuitemcheckbox", { name: "board" }),
  );
  await user.keyboard("{Escape}{Escape}");
  await user.click(await screen.findByRole("button", { name: /Kept row/ }));
  expect(await screen.findByRole("heading", { name: "T-KQ1" })).toBeTruthy();

  await user.click(sidebar.getByRole("button", { name: "Place B" }));
  expect(await screen.findByRole("button", { name: /B row/ })).toBeTruthy();
  expect(screen.queryByLabelText("Active filters")).toBeNull();
  expect(screen.queryByRole("heading", { name: "T-KQ1" })).toBeNull();

  trashed = true;
  await user.click(sidebar.getByRole("button", { name: "Place A" }));
  expect(await screen.findByLabelText("Active filters")).toBeTruthy();
  expect(await screen.findByRole("button", { name: /Kept row/ })).toBeTruthy();
  await vi.waitFor(() =>
    expect(screen.queryByRole("heading", { name: "T-KQ1" })).toBeNull(),
  );
});

test("a Plan keeps its Flow view and the ticket open beside it across a visit to the Inbox", async () => {
  const user = userEvent.setup();
  const plan = { id: "P-place", name: "Place plan", archived: false };
  const ticket = bulkTicket(1, { title: "Kept card", plan_id: plan.id });
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans") return [plan];
      if (command === "find_tickets") return [ticket];
      if (command === "show_ticket") return ticket;
      if (command === "show_plan")
        return {
          plan,
          members: [ticket],
          documents: [],
          counts: counted({ todo: 1 }),
        };
      if (command === "plan_flow")
        return planFlowFixture([ticket], [[ticket.reference], [], []]);
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  await user.click(await screen.findByRole("button", { name: /^Place plan/ }));
  await user.click(screen.getByRole("radio", { name: "Flow" }));
  const card = await screen.findByRole("button", { name: /T-KQ1 Kept card/ });
  card.focus();
  await user.keyboard("{Enter}");
  expect(
    await screen.findByRole("button", { name: "Open T-KQ1 as main view" }),
  ).toBeTruthy();

  await user.click(screen.getByRole("button", { name: /^Inbox/ }));
  expect(await screen.findByRole("heading", { name: "Inbox" })).toBeTruthy();
  await user.click(screen.getByRole("button", { name: /^Place plan/ }));

  expect(await screen.findByRole("region", { name: "Plan Flow" })).toBeTruthy();
  // Inbox closed the Tabs panel cleanly without wiping the Plan's saved ticket tab.
  const tabsToggle = await screen.findByRole("button", { name: /Tabs/ });
  await user.click(tabsToggle);
  expect(
    await screen.findByRole("button", { name: "Open T-KQ1 as main view" }),
  ).toBeTruthy();
});

test("a Plan keeps its open ticket across a visit to the Inbox", async () => {
  const user = userEvent.setup();
  const plan = { id: "P-open", name: "Open place", archived: false };
  const ticket = bulkTicket(1, { title: "Kept card", plan_id: plan.id });
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans") return [plan];
      if (command === "find_tickets") return [ticket];
      if (command === "show_ticket") return ticket;
      if (command === "show_plan")
        return {
          plan,
          members: [ticket],
          documents: [],
          counts: counted({ todo: 1 }),
        };
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  await user.click(await screen.findByRole("button", { name: /^Open place/ }));
  await user.click(screen.getByRole("radio", { name: "List" }));
  await user.click(await screen.findByRole("button", { name: /Kept card/ }));
  expect(
    await screen.findByRole("button", { name: "Open T-KQ1 as main view" }),
  ).toBeTruthy();

  await user.click(screen.getByRole("button", { name: /^Inbox/ }));
  expect(await screen.findByRole("heading", { name: "Inbox" })).toBeTruthy();
  await user.click(screen.getByRole("button", { name: /^Open place/ }));

  const tabsToggle = await screen.findByRole("button", { name: /Tabs/ });
  await user.click(tabsToggle);
  expect(
    await screen.findByRole("button", { name: "Open T-KQ1 as main view" }),
  ).toBeTruthy();
});

test("a Plan keeps its Board view across a visit to Files", async () => {
  const user = userEvent.setup();
  const plan = { id: "P-board", name: "Board place", archived: false };
  const ticket = bulkTicket(1, { title: "Board card", plan_id: plan.id });
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans") return [plan];
      if (command === "find_tickets") return [ticket];
      if (command === "show_plan")
        return {
          plan,
          members: [ticket],
          documents: [],
          counts: counted({ todo: 1 }),
        };
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  await user.click(await screen.findByRole("button", { name: /^Board place/ }));
  await user.click(screen.getByRole("radio", { name: "Board" }));
  expect(
    screen.getByRole("radio", { name: "Board" }).getAttribute("aria-checked"),
  ).toBe("true");

  await openFiles();
  await user.click(screen.getByRole("button", { name: /^Board place/ }));

  expect(
    screen.getByRole("radio", { name: "Board" }).getAttribute("aria-checked"),
  ).toBe("true");
});

test("Chats keeps the open Chat, its unsent draft and the ticket beside it across a visit to Files", async () => {
  const user = userEvent.setup();
  await import("@/features/chats/ChatsView");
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
  const client = createMockChatClient({
    records: [link],
    chats: [
      {
        chat: chatState({
          id: "place-chat",
          title: "Kept Chat",
          links: [link],
        }),
      },
      { chat: chatState({ id: "other-chat", title: "Other Chat" }) },
    ],
  });
  bridge.invoke.mockImplementation(async (command, args) => {
    if (command === "find_tickets") return [ticket];
    if (command === "show_ticket") return ticket;
    return bridgeDefault(command, args);
  });
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  const chats = await screen.findByRole("button", { name: "Chats" });
  const sidebar = chats.closest<HTMLElement>(".sidebar-body")!;
  sidebar.scrollTop = 80;
  fireEvent.scroll(sidebar);
  expect(screen.getByRole("button", { name: "Collapse sidebar" })).toBeTruthy();
  await user.click(chats);
  await user.click(
    await screen.findByRole("button", { name: "Expand sidebar" }),
  );
  sidebar.scrollTop = 20;
  fireEvent.scroll(sidebar);
  await user.click(await screen.findByRole("button", { name: /^Kept Chat/ }));
  expect(screen.getByRole("button", { name: "Collapse sidebar" })).toBeTruthy();
  fireEvent.change(await screen.findByLabelText(/^Message /), {
    target: { value: "Unsent words" },
  });
  await user.click(await screen.findByRole("button", { name: /^Other Chat/ }));
  expect(screen.getByRole("button", { name: "Collapse sidebar" })).toBeTruthy();
  await user.click(await screen.findByRole("button", { name: /^Kept Chat/ }));
  expect(
    screen.queryByRole("button", { name: "Open T-KQ1 as main view" }),
  ).toBeNull();
  await openLinkedTicketFromHeader("T-KQ1", "First");
  expect(
    await screen.findByRole("button", { name: "Open T-KQ1 as main view" }),
  ).toBeTruthy();

  await user.click(screen.getByRole("button", { name: "Collapse sidebar" }));
  await openFiles();
  expect(screen.getByRole("button", { name: "Collapse sidebar" })).toBeTruthy();
  await vi.waitFor(() => expect(sidebar.scrollTop).toBe(80));
  await user.click(screen.getByRole("button", { name: "Chats" }));
  expect(
    await screen.findByRole("button", { name: "Expand sidebar" }),
  ).toBeTruthy();

  // Leaving a main object for Files closes the Tabs panel without losing its
  // saved tabs; reopening Tabs brings T-KQ1 straight back alongside the draft.
  await user.click(await screen.findByRole("button", { name: /^Tabs/ }));
  expect(
    await screen.findByRole("button", { name: "Open T-KQ1 as main view" }),
  ).toBeTruthy();
  expect(
    (await screen.findByLabelText(/^Message /)) as HTMLTextAreaElement,
  ).toHaveProperty("value", "Unsent words");
});

test.each([false, true])(
  "deep sidebar restoration after Chats respects user scroll = %s",
  async (userScrolls) => {
    const resize = new Set<() => void>();
    const originalObserver = window.ResizeObserver;
    window.ResizeObserver = class {
      constructor(callback: ResizeObserverCallback) {
        this.refresh = () => callback([], this);
        resize.add(this.refresh);
      }
      readonly refresh: () => void;
      observe() {}
      unobserve() {}
      disconnect() {
        resize.delete(this.refresh);
      }
    };
    onTestFinished(() => {
      window.ResizeObserver = originalObserver;
    });
    bridge.invoke.mockImplementation((command, args) => {
      if (command === "list_plans")
        return Array.from({ length: 100 }, (_, index) => ({
          id: "p" + index,
          name: "Plan " + index,
          archived: false,
        }));
      return bridgeDefault(command, args);
    });
    render(<App />);
    fireEvent.click(
      await screen.findByRole("button", { name: "Show 95 more" }),
    );
    const chats = screen.getByRole("button", { name: "Chats" });
    const sidebar = chats.closest<HTMLElement>(".sidebar-body")!;
    let range = 4000;
    let position = 0;
    let opening = false;
    Object.defineProperties(sidebar, {
      clientHeight: { get: () => 500 },
      scrollHeight: { get: () => 500 + range },
      getAnimations: {
        value: () =>
          opening
            ? [
                {
                  transitionProperty: "grid-template-rows",
                  playState: "running",
                },
              ]
            : [],
      },
      scrollTop: {
        get: () => position,
        set: (value: number) => {
          position = Math.min(value, range);
        },
      },
    });
    sidebar.scrollTop = 3254;
    fireEvent.scroll(sidebar);
    fireEvent.click(chats);
    await screen.findByRole("button", { name: "Expand sidebar" });
    range = 0;
    sidebar.scrollTop = 0;
    fireEvent.scroll(sidebar);
    opening = true;
    fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true });
    await screen.findByRole("button", { name: "Collapse sidebar" });
    expect(sidebar.scrollTop).toBe(0);
    if (userScrolls) {
      fireEvent.wheel(sidebar, { deltaY: 40 });
    } else {
      // A busy WebView can still be animating after the nominal duration.
      range = 900;
      await act(async () => {
        await new Promise((resolve) => window.setTimeout(resolve, 650));
      });
      expect(sidebar.scrollTop).toBe(0);
    }
    range = 4000;
    if (userScrolls) {
      sidebar.scrollTop = 40;
      fireEvent.scroll(sidebar);
    }
    act(() => {
      for (const refresh of [...resize]) refresh();
    });
    opening = false;
    fireEvent.transitionEnd(sidebar);
    await vi.waitFor(() =>
      expect(sidebar.scrollTop).toBe(userScrolls ? 40 : 3254),
    );
    expect(await screen.findByRole("button", { name: "Plan 99" })).toBeTruthy();
  },
);

test("when an Agent disappears, Back skips the stale Agent and Forward returns to the directory", async () => {
  vi.useFakeTimers();
  let exists = true;
  bridge.invoke.mockImplementation((command, args) => {
    if (command === "agent_list")
      return exists
        ? [
            {
              id: "agent-a",
              name: "Helper",
              handle: "helper",
              handle_ambiguous: false,
              avatar: "",
              description: "",
              instructions: "",
              preferences: "",
              runs_with: { harness: "codex", model: null },
              advisers: [],
            },
          ]
        : [];
    if (command === "agent_home")
      return { chat_id: null, chat_harness: null, earlier_chat_ids: [] };
    return bridgeDefault(command, args);
  });
  render(<App />);
  const settle = (ms = 30) => act(async () => vi.advanceTimersByTimeAsync(ms));
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Inbox" }));
  await settle();
  const agents = within(
    screen.getByRole("navigation", { name: "Personal Agents" }),
  );
  fireEvent.click(agents.getByRole("button", { name: "Helper @helper" }));
  await settle();
  expect(
    agents.getByRole("button", { name: "Helper @helper", current: "page" }),
  ).toBeTruthy();
  exists = false;
  await settle(2000);
  expect(
    screen.getByRole("button", { name: "Personal Agents", current: "page" }),
  ).toBeTruthy();
  fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true });
  await settle();
  expect(
    screen.getByRole("button", { name: "Inbox", current: "page" }),
  ).toBeTruthy();
  fireEvent.keyDown(window, { key: "ArrowRight", altKey: true });
  await settle();
  expect(
    screen.getByRole("button", { name: "Personal Agents", current: "page" }),
  ).toBeTruthy();
});

test("leaving Chats restores the rail when the visit started in the rail", async () => {
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  fireEvent.click(
    await screen.findByRole("button", { name: "Collapse sidebar" }),
  );
  const workspaceViews = within(
    screen.getByRole("navigation", { name: "Workspace views" }),
  );
  const chats = workspaceViews.getByRole("button", { name: "Chats" });
  fireEvent.click(chats);
  expect(chats.getAttribute("aria-current")).toBe("page");
  fireEvent.click(screen.getByRole("button", { name: "Expand sidebar" }));
  expect(screen.getByRole("button", { name: "Collapse sidebar" })).toBeTruthy();

  fireEvent.click(workspaceViews.getByRole("button", { name: "All tickets" }));
  expect(screen.getByRole("button", { name: "Expand sidebar" })).toBeTruthy();
  fireEvent.click(chats);
  expect(screen.getByRole("button", { name: "Expand sidebar" })).toBeTruthy();
});

test("the Inbox keeps its selected entry across a visit to Files", async () => {
  const user = userEvent.setup();
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient, chatState } =
    await import("@/features/chats/mock-client");
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "inbox-place",
          title: "Waiting Chat",
          activity: "idle",
        }),
      },
    ],
  });
  bridge.invoke.mockImplementation((command: string, args?: object) =>
    command === "inbox_attention"
      ? { entries: [], reviews: [], reminders: [] }
      : bridgeDefault(command, args),
  );
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  act(() =>
    client.push("inbox-place", {
      kind: "request",
      id: "inbox-place-request",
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
  await user.click(await screen.findByRole("button", { name: /^Inbox/ }));
  await user.click(
    await screen.findByRole("button", { name: /^Waiting Chat/ }),
  );
  expect(
    await screen.findByRole("heading", { name: "Waiting Chat" }),
  ).toBeTruthy();

  await openFiles();
  await user.click(screen.getByRole("button", { name: /^Inbox/ }));

  expect(
    await screen.findByRole("heading", { name: "Waiting Chat" }),
  ).toBeTruthy();
});

test("Files comes back on Recent with its preview open, and a file deleted meanwhile drops out", async ({
  onTestFinished,
}) => {
  const user = userEvent.setup();
  const file = {
    id: "place-file",
    display_name: "kept.txt",
    original_filename: "kept.txt",
    size_bytes: 17,
    kind: "local_snapshot",
    locator: "fixture/kept",
    added_at: "2026-11-14T10:46:00Z",
  };
  let deleted = false;
  const signal = fakeChangeSignal();
  const poll = vi
    .spyOn(changeSignals, "pollWorkspaceChanges")
    .mockReturnValue(signal);
  onTestFinished(() => poll.mockRestore());
  mockFileViewReads((command: string, args?: object) => {
    if (command === "browse_attachments")
      return [attachmentBrowseFixture(file, "text")];
    if (command === "attachment_availability")
      return registeredFileAvailability(args, deleted ? [] : [file.id]);
    if (command === "inspect_attachment") {
      if (deleted) throw { code: "not_found", message: "no such file" };
      return file;
    }
    if (command === "attachment_preview") {
      if (deleted) throw { code: "not_found", message: "no such file" };
      return {
        attachment: file,
        status: "unsupported",
        media_type: null,
        message: null,
        can_open: true,
        text_excerpt: { text: "Kept preview", truncated: false },
        usage: { total: 0, legacy_drafts_pending: false, entries: [] },
      };
    }
    return bridgeDefault(command, args);
  }, bridge.invoke);
  render(<App />);
  await openFiles();
  await user.click(await screen.findByRole("radio", { name: "Recent" }));
  await user.click(await screen.findByRole("button", { name: "kept.txt" }));
  await screen.findByText("Kept preview");
  const list = document.querySelector(".attachment-list-scroll")!;
  fireEvent.scroll(list, { target: { scrollTop: 120 } });

  await user.click(screen.getByRole("button", { name: "Documents" }));
  await screen.findByRole("heading", { name: "Documents" });
  expect(screen.queryByRole("region", { name: "kept.txt" })).toBeNull();
  await openFiles();

  expect(
    screen.getByRole("radio", { name: "Recent" }).getAttribute("aria-checked"),
  ).toBe("true");
  expect(await screen.findByRole("region", { name: "kept.txt" })).toBeTruthy();
  expect(await screen.findByRole("button", { name: "kept.txt" })).toBeTruthy();
  await vi.waitFor(() =>
    expect(document.querySelector(".attachment-list-scroll")!.scrollTop).toBe(
      120,
    ),
  );

  await user.click(screen.getByRole("button", { name: "Documents" }));
  await screen.findByRole("heading", { name: "Documents" });
  const callsBeforeDeletion = bridge.invoke.mock.calls.length;
  deleted = true;
  await act(async () => signal.change());
  await openFiles();
  await screen.findByRole("button", { name: "kept.txt" });
  await vi.waitFor(() =>
    expect(screen.queryByRole("region", { name: "kept.txt" })).toBeNull(),
  );
  const afterDeletion = bridge.invoke.mock.calls.slice(callsBeforeDeletion);
  expect(afterDeletion).toContainEqual(["inspect_attachment", { id: file.id }]);
  expect(
    afterDeletion.some(([command]) => command === "attachment_preview"),
  ).toBe(false);
});

test("the Tickets page hears once that it was left, then draws nothing until it is back", async () => {
  const user = userEvent.setup();
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  await user.click(await screen.findByRole("button", { name: /^All tickets/ }));
  pageDraws.tickets = 0;
  for (const name of ["Documents", "Artifacts", "Documents"]) {
    await user.click(screen.getByRole("button", { name }));
    await screen.findByRole("heading", { name });
  }
  expect(pageDraws.tickets).toBe(1);
});

test("six page switches draw only the opened page and stay well below the 30,000 render budget", async () => {
  const user = userEvent.setup();
  const project = { ...projectForRemote, id: "project-six", name: "Six repo" };
  const ticket = bulkTicket(1, { title: "Six ticket", project_id: project.id });
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "list_projects") return [project];
    if (command === "find_tickets") return [ticket];
    if (command === "sidebar_counts")
      return {
        total: 1,
        ready: 1,
        in_progress: 0,
        unread_inbox: 0,
        runs_needing_you: 0,
      };
    return bridgeDefault(command, args);
  });
  const counter = createComponentDrawCounter();
  const { container } = render(
    <Profiler id="app" onRender={counter.onRender}>
      <App />
    </Profiler>,
  );
  counter.attach(container);
  // Warm kept pages so Projects, Documents, Chats and Tickets are all mounted.
  await user.click(await screen.findByRole("button", { name: "Projects" }));
  await screen.findByRole("heading", { name: "Projects" });
  await user.click(screen.getByRole("button", { name: "Documents" }));
  await screen.findByRole("heading", { name: "Documents" });
  await user.click(screen.getByRole("button", { name: /^Chats/ }));
  await screen.findByRole("heading", { name: "Chats" });
  await user.click(screen.getByRole("button", { name: /^All tickets/ }));

  counter.reset();
  pageDraws.tickets = 0;
  pageDraws.projects = 0;
  pageDraws.documents = 0;

  // Six page switches: Tickets -> Plans -> Documents -> Inbox -> Chats -> Tickets.
  await user.click(screen.getByRole("button", { name: "Plans" }));
  await screen.findByRole("heading", { name: "Plans" });
  const docsBeforeVisit = pageDraws.documents;
  await user.click(screen.getByRole("button", { name: "Documents" }));
  await screen.findByRole("heading", { name: "Documents" });
  await user.click(screen.getByRole("button", { name: /^Inbox/ }));
  await screen.findByRole("heading", { name: "Inbox" });
  const docsAfterLeave = pageDraws.documents;
  await user.click(screen.getByRole("button", { name: /^Chats/ }));
  await screen.findByRole("heading", { name: "Chats" });
  await user.click(screen.getByRole("button", { name: /^All tickets/ }));
  await user.click(screen.getByRole("button", { name: "Artifacts" }));
  await screen.findByRole("heading", { name: "Artifacts" });

  // Projects stayed hidden for all six switches: it must not redraw at all.
  expect(pageDraws.projects).toBe(0);
  // Documents was visited once and left once, never redrawn during unrelated switches.
  expect(docsBeforeVisit).toBe(0);
  expect(pageDraws.documents).toBe(docsAfterLeave);
  // Answers of one frame share a draw, so a slow machine spreads one visit's reads over
  // more draws. The bound leaves room for that and still catches a page that keeps drawing.
  expect(docsAfterLeave).toBeLessThanOrEqual(12);
  // Actual rendered component count across six switches stays below the 30,000 budget.
  expect(counter.total()).toBeGreaterThan(0);
  expect(counter.total()).toBeLessThan(30_000);
});

test("an open row menu on a kept page closes immediately when something else changes the page", async () => {
  const user = userEvent.setup();
  await import("@/features/chats/ChatsView");
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient, chatState } =
    await import("@/features/chats/mock-client");
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "notify-menu-chat",
          title: "Notified over menu",
        }),
      },
    ],
  });
  const project = {
    ...projectForRemote,
    id: "project-menu",
    name: "Menu repo",
  };
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "list_projects") return [project];
    return bridgeDefault(command, args);
  });
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  await user.click(await screen.findByRole("button", { name: "Projects" }));
  const projectList = await screen.findByRole("list", { name: "Projects" });
  const rowHeading = within(projectList).getByRole("button", {
    name: /^Menu repo/,
  });

  // 1. Right-click ContextMenuTarget on the kept Projects page, then a Chat notification switches the page.
  fireEvent.contextMenu(rowHeading);
  expect(
    await screen.findByRole("menu", { name: "Menu repo actions" }),
  ).toBeTruthy();
  act(() =>
    client.requestOpen({ chat_id: "notify-menu-chat", retention: "active" }),
  );
  expect(
    await screen.findByRole("heading", { name: "Notified over menu" }),
  ).toBeTruthy();
  expect(screen.queryByRole("menu")).toBeNull();

  // 2. Row "..." DropdownMenu on the kept Projects page, then another notification switches the page.
  const rail = within(
    await screen.findByRole("navigation", { name: "Projects" }),
  );
  rail.getByRole("button", { name: "Projects" }).focus();
  await user.keyboard("{Enter}");
  await user.click(
    await screen.findByRole("menuitem", { name: "All projects" }),
  );
  const actionsButton = within(
    await screen.findByRole("list", { name: "Projects" }),
  ).getByRole("button", { name: "Actions for Menu repo" });
  fireEvent.pointerDown(actionsButton, {
    button: 0,
    ctrlKey: false,
    clientX: 100,
    clientY: 100,
  });
  expect(await screen.findByRole("menu")).toBeTruthy();
  act(() =>
    client.requestOpen({ chat_id: "notify-menu-chat", retention: "active" }),
  );
  expect(
    await screen.findByRole("heading", { name: "Notified over menu" }),
  ).toBeTruthy();
  expect(screen.queryByRole("menu")).toBeNull();
});

test("Documents comes back with the same Document open", async () => {
  const user = userEvent.setup();
  const doc = {
    id: "place-doc",
    title: "Kept reader",
    body: "Paragraph kept open",
    created_at: "2026-11-01T00:00:00Z",
    updated_at: "2026-11-01T00:00:00Z",
    trashed: false,
  };
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "recent_documents")
      return [{ id: doc.id, heading: doc.title }];
    if (command === "open_document" || command === "show_document") return doc;
    if (command === "document_tags") return [];
    if (command === "document_version") return [doc.updated_at, false];
    return bridgeDefault(command, args);
  });
  render(<App />);
  await user.click(await screen.findByRole("button", { name: "Documents" }));
  await user.click(await screen.findByRole("button", { name: doc.title }));
  await screen.findByRole("heading", { name: doc.title });
  const reader = () => document.querySelector(".document-main")!;
  fireEvent.scroll(reader(), { target: { scrollTop: 80 } });
  await openFiles();
  await screen.findByRole("heading", { name: "Files" });
  // A hidden reader loses its scroll, as a browser drops it with display: none.
  reader().scrollTop = 0;
  await user.click(screen.getByRole("button", { name: "Documents" }));
  expect(await screen.findByRole("heading", { name: doc.title })).toBeTruthy();
  expect(reader().scrollTop).toBe(80);
});

test("Alt+Left and Alt+Right retrace sidebar moves, and the mouse buttons do the same", async () => {
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  await screen.findByRole("button", { name: "Artifacts" });
  const chats = await screen.findByRole("button", { name: "Chats" });
  await openFiles();
  fireEvent.click(chats);
  expect(chats.getAttribute("aria-current")).toBe("page");

  fireEvent.keyDown(document.body, altBack);
  expect(filesShown()).toBe(true);
  expect(chats.getAttribute("aria-current")).toBeNull();
  fireEvent.keyDown(document.body, altForward);
  expect(chats.getAttribute("aria-current")).toBe("page");

  // The mouse's Back and Forward buttons are 3 and 4.
  fireEvent.mouseUp(document.body, { button: 3 });
  expect(filesShown()).toBe(true);
  fireEvent.mouseUp(document.body, { button: 4 });
  expect(chats.getAttribute("aria-current")).toBe("page");

  // A new step after Back drops Forward.
  fireEvent.mouseUp(document.body, { button: 3 });
  const inbox = await screen.findByRole("button", { name: /^Inbox/ });
  fireEvent.click(inbox);
  fireEvent.mouseUp(document.body, { button: 4 });
  expect(inbox.getAttribute("aria-current")).toBe("page");
});

test("Back onto a step with the Workspace graph open shows the graph and keeps Forward", async () => {
  const openWorkspaceGraph = setupWorkspaceGraph();
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "workspace_graph")
      return {
        node_tags: {},
        total: 0,
        nodes: [],
        edges: [],
        next_cursor: null,
        omitted: false,
        omitted_groups: [],
      };
    return bridgeDefault(command, args);
  });
  render(<App />);
  await openWorkspaceGraph();
  expect(
    await screen.findByRole("region", { name: "Workspace graph" }),
  ).toBeTruthy();
  await screen.findByRole("button", { name: "Artifacts" });
  await openFiles();
  expect(filesShown()).toBe(true);

  fireEvent.keyDown(document.body, altBack);
  expect(
    await screen.findByRole("region", { name: "Workspace graph" }),
  ).toBeTruthy();
  fireEvent.keyDown(document.body, altForward);
  expect(filesShown()).toBe(true);
});

test("on macOS Cmd+[ and Cmd+] go back and forward, and Alt+Left does not", async () => {
  const platform = vi.spyOn(window.navigator, "platform", "get");
  platform.mockReturnValue("MacIntel");
  try {
    bridge.invoke.mockImplementation(bridgeDefault);
    render(<App />);
    await screen.findByRole("button", { name: "Artifacts" });
    const chats = await screen.findByRole("button", { name: "Chats" });
    await openFiles();
    fireEvent.click(chats);
    fireEvent.keyDown(document.body, altBack);
    expect(chats.getAttribute("aria-current")).toBe("page");
    fireEvent.keyDown(document.body, { key: "[", metaKey: true });
    expect(filesShown()).toBe(true);
    fireEvent.keyDown(document.body, { key: "]", metaKey: true });
    expect(chats.getAttribute("aria-current")).toBe("page");
  } finally {
    platform.mockRestore();
  }
});

test("Back and Forward keys stay with a text field", async () => {
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  await screen.findByRole("button", { name: "Artifacts" });
  const chats = await screen.findByRole("button", { name: "Chats" });
  await openFiles();
  fireEvent.click(chats);
  const field = document.createElement("input");
  document.body.append(field);
  field.focus();
  fireEvent.keyDown(field, altBack);
  expect(chats.getAttribute("aria-current")).toBe("page");
  field.remove();
  fireEvent.keyDown(document.body, altBack);
  expect(filesShown()).toBe(true);
});

test("Back restores the whole place: the Project filters and open ticket", async () => {
  const user = userEvent.setup();
  const projectA = { ...projectForRemote, id: "project-a", name: "Place A" };
  const projectB = { ...projectForRemote, id: "project-b", name: "Place B" };
  const tickets = [
    bulkTicket(1, {
      title: "Kept row",
      tags: ["board"],
      project_id: "project-a",
    }),
    bulkTicket(2, { title: "B row", project_id: "project-b" }),
  ];
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "list_projects") return [projectA, projectB];
    if (command === "ticket_tag_vocabulary")
      return tagVocabularyFixture("board");
    if (command === "find_tickets") {
      const { project, tag_ids = [] } = (
        args as { filter: { project: string | null; tag_ids?: string[] } }
      ).filter;
      return tickets.filter(
        (ticket) =>
          ticket.project_id === project &&
          tag_ids.every((id) => ticket.tags.includes(id)),
      );
    }
    if (command === "show_ticket") {
      const { reference } = args as { reference: string };
      return tickets.find((item) => item.reference === reference);
    }
    return bridgeDefault(command, args);
  });
  render(<App />);
  const sidebar = within(
    await screen.findByRole("navigation", { name: "Project scopes" }),
  );
  await user.click(await sidebar.findByRole("button", { name: "Place A" }));
  await user.click(await screen.findByRole("button", { name: "Filters" }));
  await user.click(await screen.findByRole("menuitem", { name: /^Tags/ }));
  await user.click(
    await screen.findByRole("menuitemcheckbox", { name: "board" }),
  );
  await user.keyboard("{Escape}{Escape}");
  await user.click(await screen.findByRole("button", { name: /Kept row/ }));
  expect(await screen.findByRole("heading", { name: "T-KQ1" })).toBeTruthy();

  await user.click(sidebar.getByRole("button", { name: "Place B" }));
  expect(await screen.findByRole("button", { name: /B row/ })).toBeTruthy();
  expect(screen.queryByRole("heading", { name: "T-KQ1" })).toBeNull();

  fireEvent.keyDown(document.body, altBack);
  expect(await screen.findByLabelText("Active filters")).toBeTruthy();
  expect(await screen.findByRole("heading", { name: "T-KQ1" })).toBeTruthy();
  expect(
    sidebar
      .getByRole("button", { name: "Place A" })
      .getAttribute("aria-current"),
  ).toBe("page");

  fireEvent.keyDown(document.body, altForward);
  expect(await screen.findByRole("button", { name: /B row/ })).toBeTruthy();
  expect(screen.queryByLabelText("Active filters")).toBeNull();
  expect(screen.queryByRole("heading", { name: "T-KQ1" })).toBeNull();
});

test("Back first closes a ticket beside its Chat, then leaves the Chat", async () => {
  await import("@/features/chats/ChatsView");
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
  const client = createMockChatClient({
    records: [link],
    chats: [
      {
        chat: chatState({
          id: "beside-back",
          title: "Discuss the first ticket",
          links: [link],
        }),
      },
    ],
  });
  bridge.invoke.mockImplementation(async (command, args) => {
    if (command === "find_tickets") return [ticket];
    if (command === "show_ticket") return ticket;
    return bridgeDefault(command, args);
  });
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  const chats = await screen.findByRole("button", { name: "Chats" });
  fireEvent.click(chats);
  fireEvent.click(
    await screen.findByRole("button", { name: /^Discuss the first ticket/ }),
  );
  await openLinkedTicketFromHeader("T-KQ1", "First");
  const promoteButton = await screen.findByRole("button", {
    name: "Open T-KQ1 as main view",
  });
  fireEvent.click(promoteButton);
  expect(await screen.findByRole("heading", { name: "T-KQ1" })).toBeTruthy();

  fireEvent.keyDown(document.body, altBack);
  await waitFor(() =>
    expect(screen.queryByRole("heading", { name: "T-KQ1" })).toBeNull(),
  );
  expect(chats.getAttribute("aria-current")).toBe("page");
  expect(
    await screen.findByRole("button", { name: "Open T-KQ1 as main view" }),
  ).toBeTruthy();

  // Forward promotes it again; Back twice leaves Chats for where it began.
  fireEvent.keyDown(document.body, altForward);
  expect(await screen.findByRole("heading", { name: "T-KQ1" })).toBeTruthy();
  fireEvent.keyDown(document.body, altBack);
  fireEvent.keyDown(document.body, altBack);
  expect(chats.getAttribute("aria-current")).toBeNull();
  expect(
    screen
      .getByRole("button", { name: /^All tickets/ })
      .getAttribute("aria-current"),
  ).toBe("page");
});

test("Escape closes a menu over a ticket beside a Chat first, and the ticket stays", async () => {
  const user = userEvent.setup();
  await import("@/features/chats/ChatsView");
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
  const client = createMockChatClient({
    records: [link],
    chats: [
      {
        chat: chatState({
          id: "escape-layers",
          title: "Discuss the first ticket",
          links: [link],
        }),
      },
    ],
  });
  bridge.invoke.mockImplementation(async (command, args) => {
    if (command === "find_tickets") return [ticket];
    if (command === "show_ticket") return ticket;
    return bridgeDefault(command, args);
  });
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Chats" }));
  fireEvent.click(
    await screen.findByRole("button", { name: /^Discuss the first ticket/ }),
  );
  await openLinkedTicketFromHeader("T-KQ1", "First");
  const openMain = await screen.findByRole("button", {
    name: "Open T-KQ1 as main view",
  });

  fireEvent.keyDown(screen.getByRole("button", { name: "Actions for T-KQ1" }), {
    key: "Enter",
  });
  const menu = await screen.findByRole("menu");
  await user.keyboard("{Escape}");
  await vi.waitFor(() => expect(menu.isConnected).toBe(false));
  expect(screen.getByRole("button", { name: "Open T-KQ1 as main view" })).toBe(
    openMain,
  );

  // With the menu gone, closing the tab dismisses the ticket.
  fireEvent.click(screen.getByRole("button", { name: "Close T-KQ1" }));
  await vi.waitFor(() =>
    expect(
      screen.queryByRole("button", { name: "Open T-KQ1 as main view" }),
    ).toBeNull(),
  );
});

test("Escape closes a menu over a ticket beside the Flow first, and the ticket stays", async ({
  onTestFinished,
}) => {
  const user = userEvent.setup();
  const plan = { id: "P-layers", name: "Layered flow", archived: false };
  const tickets = [
    bulkTicket(1, { title: "First", plan_id: plan.id, availability: "Ready" }),
  ];
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans") return [plan];
      if (command === "find_tickets")
        return Number(args.offset ?? 0) === 0 ? tickets : [];
      if (command === "show_plan")
        return {
          plan,
          counts: counted({ todo: 1 }),
          members: tickets,
          documents: [],
        };
      if (command === "plan_flow")
        return planFlowFixture(tickets, [["T-KQ1"], [], []]);
      if (command === "show_ticket") return tickets[0];
      return bridgeDefault(command, args);
    },
  );
  const planHeader = watchPlanHeaderWidth();
  onTestFinished(planHeader.restore);
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /^Layered flow/ }));
  fireEvent.click(screen.getByRole("radio", { name: "Flow" }));
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "T-KQ1 First" }),
    {
      key: "Enter",
    },
  );
  await screen.findByRole("button", { name: "Open T-KQ1 as main view" });

  fireEvent.keyDown(screen.getByRole("button", { name: "Actions for T-KQ1" }), {
    key: "Enter",
  });
  const menu = await screen.findByRole("menu");
  await user.keyboard("{Escape}");
  await vi.waitFor(() => expect(menu.isConnected).toBe(false));
  expect(
    screen.getByRole("button", { name: "Open T-KQ1 as main view" }),
  ).toBeTruthy();
  // The Plan stays on Flow while the ticket tab remains open beside it; with
  // Tabs open the view switch folds into a menu showing the current view.
  act(() => planHeader.narrow());
  expect(screen.getByRole("button", { name: "Flow" })).toBeTruthy();
});

test("Back to a Documents step shows the Document that step opened", async () => {
  const user = userEvent.setup();
  const docs = ["a", "b"].map((id) => ({
    id,
    title: `Document ${id.toUpperCase()}`,
    body: `Body of ${id}`,
    created_at: "2026-11-01T00:00:00Z",
    updated_at: "2026-11-01T00:00:00Z",
    trashed: false,
  }));
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "recent_documents")
      return docs.map(({ id, title }) => ({ id, heading: title }));
    if (command === "search_documents")
      return docs.map(({ id, title }) => ({ id, heading: title }));
    if (command === "open_document" || command === "show_document")
      return docs.find((doc) => doc.id === (args as { id: string }).id);
    if (command === "document_tags") return [];
    if (command === "document_version") return [docs[0]!.updated_at, false];
    return bridgeDefault(command, args);
  });
  render(<App />);
  const openFromPalette = async (title: string) => {
    fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
    const input = await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    });
    fireEvent.change(input, { target: { value: title } });
    await user.click(
      await screen.findByRole("option", { name: new RegExp(title) }),
    );
    await screen.findByRole("heading", { name: title });
  };
  await screen.findByRole("button", { name: "Artifacts" });
  await openFromPalette("Document A");
  await user.click(screen.getByRole("button", { name: /^Inbox/ }));
  await screen.findByRole("heading", { name: "Inbox" });
  await openFromPalette("Document B");

  fireEvent.keyDown(document.body, altBack);
  await screen.findByRole("heading", { name: "Inbox" });
  fireEvent.keyDown(document.body, altBack);
  expect(
    await screen.findByRole("heading", { name: "Document A" }),
  ).toBeTruthy();
  expect(screen.queryByRole("heading", { name: "Document B" })).toBeNull();
});

test("Back to a Documents step whose Document is already open does not reload it", async () => {
  const user = userEvent.setup();
  const doc = {
    id: "a",
    title: "Document A",
    body: "Body of a",
    created_at: "2026-11-01T00:00:00Z",
    updated_at: "2026-11-01T00:00:00Z",
    trashed: false,
  };
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "recent_documents" || command === "search_documents")
      return [{ id: doc.id, heading: doc.title }];
    if (command === "open_document" || command === "show_document") return doc;
    if (command === "document_tags") return [];
    if (command === "document_version") return [doc.updated_at, false];
    return bridgeDefault(command, args);
  });
  render(<App />);
  await screen.findByRole("button", { name: "Artifacts" });
  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  fireEvent.change(
    await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    }),
    { target: { value: doc.title } },
  );
  await user.click(await screen.findByRole("option", { name: /Document A/ }));
  await screen.findByRole("heading", { name: doc.title });
  const opened = () =>
    bridge.invoke.mock.calls.filter(([command]) => command === "open_document")
      .length;
  const before = opened();

  await user.click(screen.getByRole("button", { name: /^Inbox/ }));
  await screen.findByRole("heading", { name: "Inbox" });
  fireEvent.keyDown(document.body, altBack);
  await screen.findByRole("heading", { name: doc.title });
  expect(opened()).toBe(before);
});

test("a ticket link returns to the same Document and its editing session", async () => {
  const user = userEvent.setup();
  const ticket = bulkTicket(1);
  const doc = {
    id: "linked-doc",
    title: "Linked reader",
    body: "Body",
    created_at: "2026-11-01T00:00:00Z",
    updated_at: "2026-11-01T00:00:00Z",
    trashed: false,
  };
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "recent_documents")
      return [{ id: doc.id, heading: doc.title }];
    if (command === "open_document" || command === "show_document") return doc;
    if (command === "save_document") return { ...doc, title: "Edited reader" };
    if (command === "document_tags") return [];
    if (command === "document_version") return [doc.updated_at, false];
    if (command === "document_row")
      return {
        id: doc.id,
        heading: doc.title,
        plans: [],
        tickets: [
          { reference: ticket.reference, title: "First", status: "Todo" },
        ],
        tags: [],
      };
    if (command === "show_ticket") return ticket;
    if (command === "find_tickets") return [ticket];
    return bridgeDefault(command, args);
  });
  render(<App />);
  await user.click(await screen.findByRole("button", { name: "Documents" }));
  await user.click(await screen.findByRole("button", { name: doc.title }));
  await screen.findByRole("heading", { name: doc.title });
  await user.click(screen.getByRole("button", { name: "Edit" }));
  const title = screen.getByRole<HTMLTextAreaElement>("textbox", {
    name: "Title",
  });
  const link = screen.getByRole("button", { name: /T-KQ1 First/ });
  act(() => {
    fireEvent.change(title, { target: { value: "Edited reader" } });
    title.setSelectionRange(0, 6);
    link.focus();
    fireEvent.click(link);
  });
  expect(await screen.findByRole("heading", { name: "T-KQ1" })).toBeTruthy();
  const wayBack = await screen.findByRole("button", {
    name: "Back to Documents",
  });
  await user.click(wayBack);
  expect(await screen.findByRole("textbox", { name: "Title" })).toBe(title);
  expect(title).toHaveProperty("value", "Edited reader");
  expect([title.selectionStart, title.selectionEnd]).toEqual([0, 6]);
  expect(document.activeElement).toBe(link);
  expect(screen.queryByRole("heading", { name: "T-KQ1" })).toBeNull();
});

test("a palette jump from Trash opens the active ticket on its row in All tickets, and Back to Trash returns to Trash as left", async ({
  onTestFinished,
}) => {
  const user = userEvent.setup();
  // The ticket header's own way back belongs to narrow windows (CSS hides it here).
  const shownWayBacks = () =>
    screen
      .queryAllByRole("button", { name: /^Back to/ })
      .filter((button) => !button.closest(".return-to-list"));
  // jsdom has no scrollIntoView: a jump asks for its row to be brought into view.
  const originalScrollIntoView = Element.prototype.scrollIntoView;
  const scrolled = vi.fn();
  Element.prototype.scrollIntoView = scrolled;
  onTestFinished(() => {
    Element.prototype.scrollIntoView = originalScrollIntoView;
  });
  const active = bulkTicket(1, { title: "Active row" });
  const trashed = bulkTicket(2, { title: "Trashed row", trashed: true });
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "find_tickets") return [active];
    if (command === "list_trash") return [trashed];
    if (command === "show_ticket")
      return [active, trashed].find(
        (ticket) =>
          ticket.reference === (args as { reference: string }).reference,
      );
    return bridgeDefault(command, args);
  });
  render(<App />);
  await user.click(await screen.findByRole("button", { name: "Trash" }));
  await user.click(await screen.findByRole("button", { name: /Trashed row/ }));
  expect(await screen.findByRole("heading", { name: "T-KQ2" })).toBeTruthy();
  expect(shownWayBacks()).toEqual([]);

  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  fireEvent.change(
    await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    }),
    { target: { value: "T-KQ1" } },
  );
  await user.click(await screen.findByRole("option", { name: /T-KQ1/ }));

  expect(
    await screen.findByRole("heading", { name: "All tickets" }),
  ).toBeTruthy();
  expect(
    (await screen.findByRole("button", { name: /Active row/ })).getAttribute(
      "aria-pressed",
    ),
  ).toBe("true");
  expect(await screen.findByRole("heading", { name: "T-KQ1" })).toBeTruthy();
  const row = screen.getByRole("button", { name: /Active row/ });
  expect(scrolled.mock.contexts).toContain(row);
  // The way back names a place: no slash follows it.
  const wayBack = screen.getByRole("button", { name: "Back to Trash" });
  expect(wayBack.textContent).toBe("Trash");
  expect(wayBack.parentElement?.textContent).toBe("Trash");

  await user.click(wayBack);
  expect(await screen.findByRole("heading", { name: "Trash" })).toBeTruthy();
  expect(
    (await screen.findByRole("button", { name: /Trashed row/ })).getAttribute(
      "aria-pressed",
    ),
  ).toBe("true");
  expect(await screen.findByRole("heading", { name: "T-KQ2" })).toBeTruthy();
  expect(shownWayBacks()).toEqual([]);
});

test("a palette jump clears the remembered filters of All tickets that would hide the ticket", async ({
  onTestFinished,
}) => {
  const user = userEvent.setup();
  // The palette's list scrolls its highlighted option into view.
  const originalScrollIntoView = Element.prototype.scrollIntoView;
  Element.prototype.scrollIntoView = vi.fn();
  onTestFinished(() => {
    Element.prototype.scrollIntoView = originalScrollIntoView;
  });
  const hidden = bulkTicket(1, { title: "Untagged row" });
  const tagged = bulkTicket(2, { title: "Tagged row", tags: ["board"] });
  const tickets = [hidden, tagged];
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "ticket_tag_vocabulary")
      return tagVocabularyFixture("board");
    if (command === "find_tickets") {
      const { tag_ids = [] } = (args as { filter: { tag_ids?: string[] } })
        .filter;
      return tickets.filter((ticket) =>
        tag_ids.every((id) => ticket.tags.includes(id)),
      );
    }
    if (command === "show_ticket")
      return tickets.find(
        (ticket) =>
          ticket.reference === (args as { reference: string }).reference,
      );
    return bridgeDefault(command, args);
  });
  render(<App />);
  await user.click(await screen.findByRole("button", { name: "Filters" }));
  await user.click(await screen.findByRole("menuitem", { name: /^Tags/ }));
  await user.click(
    await screen.findByRole("menuitemcheckbox", { name: "board" }),
  );
  await user.keyboard("{Escape}{Escape}");
  expect(await screen.findByLabelText("Active filters")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /Untagged row/ })).toBeNull();
  await user.click(screen.getByRole("button", { name: "Trash" }));
  expect(await screen.findByRole("heading", { name: "Trash" })).toBeTruthy();

  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  fireEvent.change(
    await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    }),
    { target: { value: "T-KQ1" } },
  );
  await user.click(await screen.findByRole("option", { name: /T-KQ1/ }));

  expect(
    (await screen.findByRole("button", { name: /Untagged row/ })).getAttribute(
      "aria-pressed",
    ),
  ).toBe("true");
  expect(screen.queryByLabelText("Active filters")).toBeNull();
});

test("a palette jump clears only the filters that hide the ticket, for that visit, and the place keeps them all", async ({
  onTestFinished,
}) => {
  const workspaceToken = vi.spyOn(bridge.token, "next").mockReturnValue(0);
  onTestFinished(() => workspaceToken.mockRestore());
  const user = userEvent.setup();
  const originalScrollIntoView = Element.prototype.scrollIntoView;
  Element.prototype.scrollIntoView = vi.fn();
  onTestFinished(() => {
    Element.prototype.scrollIntoView = originalScrollIntoView;
  });
  const hidden = bulkTicket(1, { title: "Untagged row" });
  const tagged = bulkTicket(2, { title: "Tagged row", tags: ["board"] });
  const tickets = [hidden, tagged];
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "ticket_tag_vocabulary")
      return tagVocabularyFixture("board");
    if (command === "find_tickets") {
      const { tag_ids = [], status } = (
        args as { filter: { tag_ids?: string[]; status: string | null } }
      ).filter;
      return tickets.filter(
        (ticket) =>
          tag_ids.every((id) => ticket.tags.includes(id)) &&
          (!status || ticket.status === status),
      );
    }
    if (command === "show_ticket")
      return tickets.find(
        (ticket) =>
          ticket.reference === (args as { reference: string }).reference,
      );
    return bridgeDefault(command, args);
  });
  render(<App />);
  // Two filters: Tags board hides the Untagged row; Status Todo hides nothing.
  await user.click(await screen.findByRole("button", { name: "Filters" }));
  await user.click(await screen.findByRole("menuitem", { name: /^Tags/ }));
  await user.click(
    await screen.findByRole("menuitemcheckbox", { name: "board" }),
  );
  await user.keyboard("{Escape}");
  expect(document.activeElement).toBe(
    screen.getByRole("menuitem", { name: /^Tags/ }),
  );
  expect(screen.queryByLabelText("Active filters")).toBeNull();
  await user.click(await screen.findByRole("menuitem", { name: /^Status/ }));
  await user.click(await screen.findByRole("menuitemradio", { name: /^Todo/ }));
  const chips = () => screen.getByLabelText("Active filters").textContent;
  await vi.waitFor(() => {
    expect(chips()).toContain("board");
    expect(chips()).toContain("Todo");
  });
  await user.click(screen.getByRole("button", { name: "Trash" }));
  expect(await screen.findByRole("heading", { name: "Trash" })).toBeTruthy();

  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  fireEvent.change(
    await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    }),
    { target: { value: "T-KQ1" } },
  );
  await user.click(await screen.findByRole("option", { name: /T-KQ1/ }));

  // The filter that hides the ticket is off for the visit; the other stays on.
  expect(
    (await screen.findByRole("button", { name: /Untagged row/ })).getAttribute(
      "aria-pressed",
    ),
  ).toBe("true");
  await vi.waitFor(() => {
    expect(chips()).not.toContain("board");
    expect(chips()).toContain("Todo");
  });

  // Closing the ticket ends the visit: the remembered filters are all back.
  fireEvent.keyDown(await screen.findByRole("heading", { name: "T-KQ1" }), {
    key: "Escape",
  });
  await vi.waitFor(() => {
    expect(chips()).toContain("board");
    expect(chips()).toContain("Todo");
  });
  await vi.waitFor(() =>
    expect(screen.queryByRole("button", { name: /Untagged row/ })).toBeNull(),
  );

  // And leaving through the sidebar while a jump is still active keeps both remembered filters.
  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  fireEvent.change(
    await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    }),
    { target: { value: "T-KQ1" } },
  );
  await user.click(await screen.findByRole("option", { name: /T-KQ1/ }));
  await vi.waitFor(() => {
    expect(chips()).not.toContain("board");
    expect(chips()).toContain("Todo");
  });
  await user.click(screen.getByRole("button", { name: "Trash" }));
  expect(await screen.findByRole("heading", { name: "Trash" })).toBeTruthy();
  await user.click(screen.getByRole("button", { name: /^All tickets/ }));
  await vi.waitFor(() => {
    expect(chips()).toContain("board");
    expect(chips()).toContain("Todo");
  });
});

test("a link to a ticket that no longer exists shows its error with the way back", async () => {
  const user = userEvent.setup();
  const file = {
    id: "gone-file",
    display_name: "linked.txt",
    original_filename: "linked.txt",
    size_bytes: 17,
    kind: "local_snapshot",
    locator: "fixture/linked",
    added_at: "2026-11-14T10:46:00Z",
  };
  mockFileViewReads((command: string, args?: object) => {
    if (command === "find_tickets") return [bulkTicket(1)];
    if (command === "show_ticket") {
      if ((args as { reference: string }).reference === "T-KQ9")
        throw { code: "not_found", message: "T-KQ9 was not found" };
      return bulkTicket(1);
    }
    if (command === "browse_attachments")
      return [attachmentBrowseFixture(file, "text")];
    if (command === "attachment_availability")
      return registeredFileAvailability(args, [file.id]);
    if (command === "attachment_preview")
      return {
        attachment: file,
        status: "unsupported",
        media_type: null,
        message: null,
        can_open: true,
        text_excerpt: { text: "Linked preview", truncated: false },
        usage: {
          total: 1,
          legacy_drafts_pending: false,
          entries: [
            {
              kind: "ticket_attachment",
              owner: "9",
              label: "T-KQ9 · Deleted ticket",
              trashed: false,
              target: { kind: "ticket", id: "T-KQ9" },
            },
          ],
        },
      };
    return bridgeDefault(command, args);
  }, bridge.invoke);
  render(<App />);
  await openFiles();
  await user.click(await screen.findByRole("radio", { name: "Recent" }));
  await user.click(await screen.findByRole("button", { name: "linked.txt" }));
  const pane = await screen.findByRole("region", { name: "linked.txt" });
  const details = within(pane).getByRole("button", { name: "Details" });
  if (details.getAttribute("aria-pressed") !== "true")
    await user.click(details);
  await user.click(
    await within(
      await within(pane).findByRole("complementary", { name: "Details" }),
    ).findByRole("button", { name: "T-KQ9 · Deleted ticket" }),
  );

  expect(await screen.findByText("Couldn't load T-KQ9")).toBeTruthy();
  const wayBack = screen.getByRole("button", { name: "Back to Files" });
  expect(wayBack.parentElement?.textContent).toBe("Files");
  await user.click(wayBack);
  expect(
    await screen.findByRole("region", { name: "linked.txt" }),
  ).toBeTruthy();
});

test("a Chat notification closes an open graph to show the Chat, and Back returns to the graph", async () => {
  const openWorkspaceGraph = setupWorkspaceGraph();
  await import("@/features/chats/ChatsView");
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient, chatState } =
    await import("@/features/chats/mock-client");
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "graph-notify-chat",
          title: "Notified over graph",
        }),
      },
    ],
  });
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "workspace_graph")
      return {
        node_tags: {},
        total: 0,
        nodes: [],
        edges: [],
        next_cursor: null,
        omitted: false,
        omitted_groups: [],
      };
    return bridgeDefault(command, args);
  });
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  await openWorkspaceGraph();
  expect(
    await screen.findByRole("region", { name: "Workspace graph" }),
  ).toBeTruthy();

  act(() =>
    client.requestOpen({ chat_id: "graph-notify-chat", retention: "active" }),
  );
  expect(
    await screen.findByRole("heading", { name: "Notified over graph" }),
  ).toBeTruthy();
  expect(screen.queryByRole("region", { name: "Workspace graph" })).toBeNull();

  fireEvent.keyDown(document.body, altBack);
  expect(
    await screen.findByRole("region", { name: "Workspace graph" }),
  ).toBeTruthy();
});

test("Back restores the Documents reader after following a ticket link, and closes it when returning to the Documents list", async () => {
  const user = userEvent.setup();
  const ticket = bulkTicket(1);
  const doc = {
    id: "step-doc",
    title: "Step reader",
    body: "Body",
    created_at: "2026-11-01T00:00:00Z",
    updated_at: "2026-11-01T00:00:00Z",
    trashed: false,
  };
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "recent_documents" || command === "search_documents")
      return [{ id: doc.id, heading: doc.title }];
    if (command === "open_document" || command === "show_document") return doc;
    if (command === "document_tags") return [];
    if (command === "document_version") return [doc.updated_at, false];
    if (command === "document_row")
      return {
        id: doc.id,
        heading: doc.title,
        plans: [],
        tickets: [
          { reference: ticket.reference, title: "First", status: "Todo" },
        ],
        tags: [],
      };
    if (command === "show_ticket") return ticket;
    if (command === "find_tickets") return [ticket];
    return bridgeDefault(command, args);
  });
  render(<App />);
  // 1. Visit Documents list through Files, open doc from palette, then Back:
  // the Documents list step closes the reader.
  await openFiles();
  await user.click(await screen.findByRole("button", { name: "Documents" }));
  await screen.findByRole("heading", { name: "Documents" });
  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  fireEvent.change(
    await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    }),
    { target: { value: doc.title } },
  );
  await user.click(await screen.findByRole("option", { name: /Step reader/ }));
  await screen.findByRole("heading", { name: doc.title });

  fireEvent.keyDown(document.body, altBack);
  await vi.waitFor(() =>
    expect(screen.queryByRole("heading", { name: doc.title })).toBeNull(),
  );
  expect(screen.getByRole("heading", { name: "Documents" })).toBeTruthy();

  // 2. Open the Document, follow its ticket link, then Back: the reader reopens.
  await user.click(await screen.findByRole("button", { name: doc.title }));
  await screen.findByRole("heading", { name: doc.title });
  await user.click(await screen.findByRole("button", { name: /T-KQ1 First/ }));
  expect(await screen.findByRole("heading", { name: "T-KQ1" })).toBeTruthy();

  fireEvent.keyDown(document.body, altBack);
  expect(await screen.findByRole("heading", { name: doc.title })).toBeTruthy();
});

test("a Document dropped on return does not reappear with an error on Back", async () => {
  const user = userEvent.setup();
  let gone = false;
  const doc = {
    id: "vanished-doc",
    title: "Vanished note",
    body: "Body",
    created_at: "2026-11-01T00:00:00Z",
    updated_at: "2026-11-01T00:00:00Z",
    trashed: false,
  };
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "recent_documents")
      return gone ? [] : [{ id: doc.id, heading: doc.title }];
    if (command === "open_document" || command === "show_document") {
      if (gone) throw { code: "not_found", message: "Document not found" };
      return doc;
    }
    if (command === "document_version") {
      if (gone) throw { code: "not_found", message: "Document not found" };
      return [doc.updated_at, false];
    }
    if (command === "document_tags") return [];
    return bridgeDefault(command, args);
  });
  render(<App />);
  await user.click(await screen.findByRole("button", { name: "Documents" }));
  await user.click(await screen.findByRole("button", { name: doc.title }));
  await screen.findByRole("heading", { name: doc.title });

  await openFiles();
  gone = true;
  await user.click(screen.getByRole("button", { name: "Documents" }));
  await vi.waitFor(() =>
    expect(screen.queryByRole("heading", { name: doc.title })).toBeNull(),
  );

  await openFiles();
  fireEvent.keyDown(document.body, altBack);
  await screen.findByRole("heading", { name: "Documents" });
  expect(screen.queryByText(/Couldn't open the Document/i)).toBeNull();
});

test("Back never restores a ticket beside a different Chat opened meanwhile", async () => {
  const user = userEvent.setup();
  await import("@/features/chats/ChatsView");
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
  const client = createMockChatClient({
    records: [link],
    chats: [
      {
        chat: chatState({
          id: "chat-a",
          title: "Chat Alpha",
          links: [link],
        }),
      },
      {
        chat: chatState({
          id: "chat-b",
          title: "Chat Beta",
        }),
      },
    ],
  });
  bridge.invoke.mockImplementation(async (command, args) => {
    if (command === "find_tickets") return [ticket];
    if (command === "show_ticket") return ticket;
    return bridgeDefault(command, args);
  });
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  await user.click(await screen.findByRole("button", { name: "Chats" }));
  await user.click(await screen.findByRole("button", { name: /^Chat Alpha/ }));
  await openLinkedTicketFromHeader("T-KQ1", "First");
  expect(
    await screen.findByRole("button", { name: "Open T-KQ1 as main view" }),
  ).toBeTruthy();

  await openFiles();
  act(() => client.requestOpen({ chat_id: "chat-b", retention: "active" }));
  expect(
    await screen.findByRole("heading", { name: "Chat Beta" }),
  ).toBeTruthy();

  // Back to Files, then Back to the earlier Chats step: T-KQ1 must not appear
  // beside Chat Beta.
  fireEvent.keyDown(document.body, altBack);
  await screen.findByRole("heading", { name: "Files" });
  fireEvent.keyDown(document.body, altBack);
  expect(
    await screen.findByRole("heading", { name: "Chat Beta" }),
  ).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Open T-KQ1 as main view" }),
  ).toBeNull();
});

test("minimizing an expanded Inbox Chat keeps it open and closing it clears the saved Inbox place", async () => {
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient, chatState } =
    await import("@/features/chats/mock-client");
  const chats = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "inbox-expand",
          title: "Needs approval",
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
  bridge.invoke.mockImplementation(bridgeDefault);
  render(
    <ChatClientContext value={chats}>
      <App />
    </ChatClientContext>,
  );
  fireEvent.click(await screen.findByRole("button", { name: /^Inbox/ }));
  fireEvent.click(
    await screen.findByRole("button", { name: /^Needs approval/ }),
  );
  expect(
    await screen.findByRole("heading", { name: "Needs approval" }),
  ).toBeTruthy();

  fireEvent.keyDown(screen.getByRole("button", { name: "Chat actions" }), {
    key: "Enter",
  });
  fireEvent.click(await screen.findByRole("menuitem", { name: "Expand Chat" }));
  expect(
    document.querySelector(".ticket-workspace")?.classList.contains("expanded"),
  ).toBe(true);

  fireEvent.keyDown(screen.getByRole("button", { name: "Chat actions" }), {
    key: "Enter",
  });
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Show beside the list" }),
  );
  expect(
    document.querySelector(".ticket-workspace")?.classList.contains("expanded"),
  ).toBe(false);
  expect(screen.getByRole("heading", { name: "Needs approval" })).toBeTruthy();

  fireEvent.keyDown(screen.getByRole("button", { name: "Chat actions" }), {
    key: "Enter",
  });
  fireEvent.click(await screen.findByRole("menuitem", { name: "Close Chat" }));
  await waitFor(() =>
    expect(
      screen.queryByRole("heading", { name: "Needs approval" }),
    ).toBeNull(),
  );

  await openFiles();
  await screen.findByRole("heading", { name: "Files" });
  fireEvent.click(screen.getByRole("button", { name: /^Inbox/ }));
  const row = await screen.findByRole("button", { name: /^Needs approval/ });
  await act(async () => {});
  expect(row.closest(".inbox-entry")?.getAttribute("aria-current")).not.toBe(
    "true",
  );
  expect(screen.queryByRole("heading", { name: "Needs approval" })).toBeNull();
});

test("Back shortcut from Settings returns focus to the sidebar Settings button", async () => {
  const user = userEvent.setup();
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  const settingsBtn = await screen.findByRole("button", { name: "Settings" });
  await user.click(settingsBtn);
  const appearance = await screen.findByRole("button", { name: "Appearance" });
  appearance.focus();
  expect(document.activeElement).toBe(appearance);

  fireEvent.keyDown(appearance, altBack);
  await vi.waitFor(() =>
    expect(document.activeElement).toBe(
      document.getElementById("sidebar-settings"),
    ),
  );
});

test("deleting a Document while its graph covers the reader closes it quietly when the graph closes", async () => {
  const user = userEvent.setup();
  let gone = false;
  const doc = {
    id: "graph-covered-doc",
    title: "Covered note",
    body: "Body",
    created_at: "2026-11-01T00:00:00Z",
    updated_at: "2026-11-01T00:00:00Z",
    trashed: false,
  };
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "recent_documents")
      return gone ? [] : [{ id: doc.id, heading: doc.title }];
    if (command === "open_document" || command === "show_document") {
      if (gone) throw { code: "not_found", message: "Document not found" };
      return doc;
    }
    if (command === "document_version") {
      if (gone) throw { code: "not_found", message: "Document not found" };
      return [doc.updated_at, false];
    }
    if (command === "document_tags") return [];
    if (command === "context_graph" || command === "context_graph_expanded")
      return {
        nodes: [
          {
            id: doc.id,
            kind: "document",
            title: doc.title,
            ticket_reference: null,
            status: null,
            project_id: null,
            plan_id: null,
          },
        ],
        edges: [],
      };
    return bridgeDefault(command, args);
  });
  render(<App />);
  await user.click(await screen.findByRole("button", { name: "Documents" }));
  await user.click(await screen.findByRole("button", { name: doc.title }));
  await screen.findByRole("heading", { name: doc.title });

  await user.click(screen.getByRole("button", { name: "Document actions" }));
  await user.click(
    await screen.findByRole("menuitem", { name: "Open in graph" }),
  );
  const backFromGraph = await screen.findByRole("button", {
    name: /Back to /,
  });
  gone = true;
  await user.click(backFromGraph);

  await vi.waitFor(() =>
    expect(screen.queryByRole("heading", { name: doc.title })).toBeNull(),
  );
  expect(screen.getByRole("heading", { name: "Documents" })).toBeTruthy();
});

test("palette jump and Back from Inbox open the target ticket instead of the remembered scope ticket", async () => {
  const user = userEvent.setup();
  const tickets = [
    bulkTicket(1, { reference: "T-KQ1", title: "Remembered ticket" }),
    bulkTicket(2, { reference: "T-KQ2", title: "Jumped ticket" }),
  ];
  bridge.invoke.mockImplementation(
    (command: string, args?: { reference?: string }) => {
      if (command === "find_tickets") return tickets;
      if (command === "show_ticket")
        return (
          tickets.find((item) => item.reference === args?.reference) ??
          tickets[0]!
        );
      if (command === "search_workspace")
        return {
          documents: [],
          projects: [],
          plans: [],
          tickets: tickets.map((item) => ({
            reference: item.reference,
            title: item.title,
            status: item.status,
          })),
          tags: [],
        };
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  // Open T-KQ1 in All tickets so All tickets remembers it.
  await user.click(
    await screen.findByRole("button", { name: /Remembered ticket/ }),
  );
  expect(await screen.findByRole("heading", { name: "T-KQ1" })).toBeTruthy();

  // Visit Inbox, then palette-jump to T-KQ2: T-KQ2 must stay open (not T-KQ1).
  await user.click(screen.getByRole("button", { name: /^Inbox/ }));
  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  fireEvent.change(
    await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    }),
    { target: { value: "Jumped" } },
  );
  await user.click(
    await screen.findByRole("option", { name: /Jumped ticket/ }),
  );
  expect(await screen.findByRole("heading", { name: "T-KQ2" })).toBeTruthy();
  expect(screen.queryByRole("heading", { name: "T-KQ1" })).toBeNull();

  // Back lands on Inbox, then Back again lands on the earlier T-KQ1 step while
  // All tickets now remembers T-KQ2: T-KQ1 must stay open, not T-KQ2.
  fireEvent.keyDown(document.body, altBack);
  await vi.waitFor(() =>
    expect(screen.queryByRole("heading", { name: "T-KQ2" })).toBeNull(),
  );
  fireEvent.keyDown(document.body, altBack);
  expect(await screen.findByRole("heading", { name: "T-KQ1" })).toBeTruthy();
  expect(screen.queryByRole("heading", { name: "T-KQ2" })).toBeNull();

  // Forward back through Inbox to T-KQ2's step restores T-KQ2 (not T-KQ1).
  fireEvent.keyDown(document.body, { key: "ArrowRight", altKey: true });
  await vi.waitFor(() =>
    expect(screen.queryByRole("heading", { name: "T-KQ1" })).toBeNull(),
  );
  fireEvent.keyDown(document.body, { key: "ArrowRight", altKey: true });
  expect(await screen.findByRole("heading", { name: "T-KQ2" })).toBeTruthy();
  expect(screen.queryByRole("heading", { name: "T-KQ1" })).toBeNull();
});

test("Settings names the ticket its history Back will return to, not a later live selection", async () => {
  const user = userEvent.setup();
  const ticketA = { ...bulkTicket(1), title: "Ticket Alpha" };
  const ticketB = { ...bulkTicket(2), title: "Ticket Beta" };
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "find_tickets" || command === "find_tickets_with_updates") {
      const items = [ticketA, ticketB];
      return command === "find_tickets"
        ? items
        : items.map((ticket) => ({ ticket, latest_update: null }));
    }
    if (command === "show_ticket") {
      const reference = (args as { reference?: string } | undefined)?.reference;
      return reference === "T-KQ2" ? ticketB : ticketA;
    }
    return bridgeDefault(command, args);
  });
  render(<App />);
  await user.click(await screen.findByRole("button", { name: /Ticket Alpha/ }));
  expect(await screen.findByRole("heading", { name: "T-KQ1" })).toBeTruthy();

  await user.click(screen.getByRole("button", { name: "Settings" }));
  expect(
    await screen.findByRole("button", { name: "Back to T-KQ1" }),
  ).toBeTruthy();

  // Leave Settings to Automations via the palette, then palette-jump to Ticket B.
  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  fireEvent.change(
    await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    }),
    { target: { value: "Automations" } },
  );
  await user.click(await screen.findByRole("option", { name: /Automations/ }));
  expect(
    await screen.findByRole("heading", { name: "Automations" }),
  ).toBeTruthy();

  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  fireEvent.change(
    await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    }),
    { target: { value: "Ticket Beta" } },
  );
  await user.click(await screen.findByRole("option", { name: /Ticket Beta/ }));
  expect(await screen.findByRole("heading", { name: "T-KQ2" })).toBeTruthy();

  // Press Back twice to return to Settings: the Back label must still name T-KQ1, not T-KQ2.
  fireEvent.keyDown(document.body, altBack);
  expect(
    await screen.findByRole("heading", { name: "Automations" }),
  ).toBeTruthy();
  fireEvent.keyDown(document.body, altBack);
  expect(
    await screen.findByRole("button", { name: "Back to T-KQ1" }),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Back to T-KQ2" })).toBeNull();
});

test("Back and Forward step through a ticket opened from an Inbox Chat", async () => {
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
          id: "inbox-history",
          title: "Inbox history chat",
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
    await screen.findByRole("button", { name: /^Inbox history chat/ }),
  );
  await openLinkedTicketFromHeader("T-KQ1", "First");
  expect(await screen.findByRole("heading", { name: "T-KQ1" })).toBeTruthy();
  expect(inbox.getAttribute("aria-current")).toBe("page");
  expect(screen.getByRole("button", { name: "Collapse sidebar" })).toBeTruthy();

  // Back closes the ticket beside the Inbox Chat.
  fireEvent.keyDown(document.body, altBack);
  await vi.waitFor(() =>
    expect(screen.queryByRole("heading", { name: "T-KQ1" })).toBeNull(),
  );
  expect(
    screen.getByRole("heading", { name: "Inbox history chat" }),
  ).toBeTruthy();

  // Forward restores the ticket beside the same Inbox Chat.
  fireEvent.keyDown(document.body, { key: "ArrowRight", altKey: true });
  expect(await screen.findByRole("heading", { name: "T-KQ1" })).toBeTruthy();
  expect(
    document
      .querySelector(".ticket-workspace")
      ?.hasAttribute("data-chat-beside"),
  ).toBe(true);
});

test("a linked ticket takes the Chat details slot and gives it back on Escape or Close", async () => {
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient } = await import("@/features/chats/mock-client");
  const { deepApprovalChat } =
    await import("@/features/chats/sub-agent-part-fixtures");
  const ticket = { ...bulkTicket(1), reference: "T-AX215" };
  const link = {
    kind: "ticket" as const,
    id: ticket.id,
    reference: ticket.reference,
    title: "Linked ticket",
    status: "Todo",
  };
  const chat = deepApprovalChat();
  chat.chat.links.push(link);
  chat.chat.turn_running = true;
  const client = createMockChatClient({ records: [link], chats: [chat] });
  const stop = vi.spyOn(client, "stop");
  bridge.invoke.mockImplementation(async (command, args) => {
    if (command === "find_tickets") return [ticket];
    if (command === "show_ticket") return ticket;
    return bridgeDefault(command, args);
  });
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );

  fireEvent.click(await screen.findByRole("button", { name: "Chats" }));
  fireEvent.click(
    await screen.findByRole("button", {
      name: new RegExp(`^${chat.chat.title}`),
    }),
  );
  // Details starts closed (T-UB951); open it before checking the sidebar slot.
  fireEvent.click(await screen.findByRole("button", { name: /^Details/ }));
  await screen.findByRole("complementary", { name: "Chat details" });
  const conversation = screen.getByRole("region", { name: chat.chat.title });
  const contextTrigger = await findChatContextTrigger(conversation);

  contextTrigger.focus();
  await openLinkedTicketFromHeader("T-AX215", "Linked ticket", conversation);
  const panel = await screen.findByRole("complementary", { name: "Tabs" });
  expect(
    await within(panel).findByRole("button", {
      name: "Open T-AX215 as main view",
    }),
  ).toBeTruthy();
  expect(
    within(panel).queryByRole("button", { name: "Close ticket details" }),
  ).toBeNull();
  fireEvent.click(within(panel).getByRole("button", { name: "Close T-AX215" }));
  expect(
    screen.queryByRole("button", { name: "Open T-AX215 as main view" }),
  ).toBeNull();
  expect(stop).not.toHaveBeenCalled();

  await openLinkedTicketFromHeader("T-AX215", "Linked ticket", conversation);
  await screen.findByRole("button", { name: "Open T-AX215 as main view" });
  const composer = within(conversation).getByRole("textbox");
  composer.focus();
  fireEvent.keyDown(composer, { key: "Escape" });
  expect(stop).toHaveBeenCalledTimes(1);
  expect(
    screen.getByRole("button", { name: "Open T-AX215 as main view" }),
  ).toBeTruthy();
});

test("Escape from the pinned Chat details returns to Main Chat after Tree Switch", async () => {
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient } = await import("@/features/chats/mock-client");
  const { deepApprovalChat } =
    await import("@/features/chats/sub-agent-part-fixtures");
  const chat = deepApprovalChat();
  const client = createMockChatClient({ chats: [chat] });
  const stop = vi.spyOn(client, "stop");
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Chats" }));
  fireEvent.click(
    await screen.findByRole("button", {
      name: new RegExp(`^${chat.chat.title}`),
    }),
  );

  fireEvent.click(await screen.findByRole("button", { name: /^Details/ }));
  const sidebar = within(
    await screen.findByRole("complementary", { name: "Chat details" }),
  );
  const child = sidebar.getByRole("button", {
    name: /^Check edge-case clock skew/,
  });
  fireEvent.click(child);
  await screen.findByRole("heading", { name: "Check edge-case clock skew" });

  const activity = sidebar.getByRole("button", { name: /^Activity/ });
  activity.focus();
  fireEvent.keyDown(activity, { key: "Escape" });

  expect(
    await screen.findByRole("heading", { name: chat.chat.title }),
  ).toBeTruthy();
  expect(document.activeElement).toBe(child);
  expect(stop).not.toHaveBeenCalled();
});

test.each([
  { destination: "Chats", compact: false },
  { destination: "Chats", compact: true },
  { destination: "Inbox", compact: false },
  { destination: "Inbox", compact: true },
])(
  "closing a ticket from Context restores its $destination chip (compact $compact)",
  async ({ destination, compact }) => {
    viewportState.narrowViewport = compact;
    const { ChatClientContext } = await import("@/features/chats/client");
    const { createMockChatClient } =
      await import("@/features/chats/mock-client");
    const { deepApprovalChat } =
      await import("@/features/chats/sub-agent-part-fixtures");
    const ticket = { ...bulkTicket(1), reference: "T-AX215" };
    const link = {
      kind: "ticket" as const,
      id: ticket.id,
      reference: ticket.reference,
      title: "Linked ticket",
      status: "Todo",
    };
    const chat = deepApprovalChat();
    chat.chat.links.push(link);
    const client = createMockChatClient({ records: [link], chats: [chat] });
    bridge.invoke.mockImplementation(async (command, args) => {
      if (command === "find_tickets") return [ticket];
      if (command === "show_ticket") return ticket;
      return bridgeDefault(command, args);
    });
    render(
      <ChatClientContext value={client}>
        <App />
      </ChatClientContext>,
    );
    if (compact)
      fireEvent.click(
        await screen.findByRole("button", { name: /^Open navigation/ }),
      );
    fireEvent.click(
      await screen.findByRole("button", {
        name: new RegExp(`^${destination}`),
      }),
    );
    fireEvent.click(
      await screen.findByRole("button", {
        name: new RegExp(`^${chat.chat.title}`),
      }),
    );
    fireEvent.click(await screen.findByRole("button", { name: /^Details/ }));

    const role = compact ? "dialog" : "complementary";
    const detailsName = compact ? "Details" : "Chat details";
    const sidebar = within(
      await screen.findByRole(role, {
        name: detailsName,
      }),
    );
    const context = sidebar.getByRole("button", { name: "Context" });
    if (context.getAttribute("aria-expanded") !== "true")
      fireEvent.click(context);
    const chip = await sidebar.findByRole("button", {
      name: "Open T-AX215 Linked ticket",
    });
    chip.focus();
    fireEvent.click(chip);

    if (destination === "Chats") {
      const openMain = await screen.findByRole("button", {
        name: "Open T-AX215 as main view",
      });
      expect(openMain).toBeTruthy();
      fireEvent.click(screen.getByRole("button", { name: "Close T-AX215" }));
      await vi.waitFor(() =>
        expect(
          screen.queryByRole("button", { name: "Open T-AX215 as main view" }),
        ).toBeNull(),
      );
      const restored = within(await openChatContext());
      const restoredChip = await restored.findByRole("button", {
        name: "Open T-AX215 Linked ticket",
      });
      expect(restoredChip).toBeTruthy();
    } else {
      const ticketHeading = await screen.findByRole("heading", {
        name: "T-AX215",
      });
      fireEvent.keyDown(ticketHeading, { key: "Escape" });
      if (compact) {
        await vi.waitFor(() =>
          expect(screen.queryByRole("heading", { name: "T-AX215" })).toBeNull(),
        );
        fireEvent.click(
          await screen.findByRole("button", { name: /^Details/ }),
        );
      }
      const restored = within(
        await screen.findByRole(role, { name: detailsName }),
      );
      const restoredChip = await restored.findByRole("button", {
        name: "Open T-AX215 Linked ticket",
      });
      expect(restoredChip).toBeTruthy();
      if (!compact) {
        await vi.waitFor(() =>
          expect(document.activeElement).toBe(restoredChip),
        );
      }
    }
  },
);
