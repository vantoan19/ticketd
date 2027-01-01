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

import { ChatClientContext } from "@/features/chats/client";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import type { PlanningSettings } from "@/lib/api/today";
import { updateClient } from "@/features/updates/client";
import {
  clearWorkspaceFailure,
  reportWorkspaceFailure,
} from "@/lib/workspace-state";
import type { StorageSnapshot } from "@/lib/api/worktree-storage";
import { chooseFilter } from "@/test/filters";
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
import {
  attachmentBrowseFixture,
  bridgeDefault,
  mockFileViewReads,
  registeredFileAvailability,
} from "@/test/bridge-defaults";
import { planFlowFixture } from "@/test/plan-work-fixture";
import {
  altBack,
  bridge,
  bulkTicket,
  counted,
  findChatContextTrigger,
  hideSetupChecklist,
  installNativeZoomBridge,
  openChatContext,
  openLinkedTicketFromHeader,
  openNewTicket,
  projectForRemote,
  renderBulk,
  resizeViewport,
  setupAppTestLifecycle,
  tagVocabularyFixture,
  sidebarNewTicket,
  viewportState,
  withHealthyCli,
  openFiles,
} from "./app-test-harness";

setupAppTestLifecycle();

/** One ticket for an unfiltered read, none once a search or filter narrows it. */
function unfilteredOnly(args: unknown) {
  const filter = (
    args as {
      filter?: {
        query?: string;
        tags?: string[];
        tag_ids?: string[];
        status?: string | null;
      };
    }
  )?.filter;
  const narrowed =
    Boolean(filter?.query) ||
    (filter?.tags?.length ?? 0) > 0 ||
    (filter?.tag_ids?.length ?? 0) > 0 ||
    Boolean(filter?.status);
  return narrowed ? [] : [bulkTicket(1)];
}

test("Settings opens on Set up ticketd while it is unfinished, and on Appearance once it is hidden", async () => {
  bridge.invoke.mockImplementation(withHealthyCli);
  const first = render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Settings" }));
  expect(
    await screen.findByRole("heading", { level: 1, name: "Set up ticketd" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Hide checklist" }));
  first.unmount();
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Settings" }));
  expect(
    await screen.findByRole("heading", { level: 1, name: "Appearance" }),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: /^Set up ticketd/ })).toBeNull();
});

test("Settings opens on the page that needs the person, ahead of Set up ticketd, with its mark and the sidebar Settings notice", async () => {
  // The default bridge has no ticketd command on this computer.
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  const settings = await screen.findByRole("button", { name: "Settings" });
  await waitFor(() =>
    expect(settings.getAttribute("aria-description")).toBe(
      "Command needs setup",
    ),
  );
  fireEvent.click(settings);
  expect(
    await screen.findByRole("heading", { level: 1, name: "Command line" }),
  ).toBeTruthy();
  const nav = within(
    screen.getByRole("navigation", { name: "Settings sections" }),
  );
  expect(
    within(nav.getByRole("button", { name: /^Command line/ })).getByRole(
      "img",
      { name: "Needs setup" },
    ),
  ).toBeTruthy();
});

test("with nothing to fix, Settings opens on the page last used", async () => {
  hideSetupChecklist();
  bridge.invoke.mockImplementation(withHealthyCli);
  const first = render(<App />);
  await act(async () => {});
  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  expect(
    await screen.findByRole("heading", { level: 1, name: "Appearance" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Attention" }));
  expect(
    await screen.findByRole("heading", { level: 1, name: "Attention" }),
  ).toBeTruthy();
  first.unmount();
  render(<App />);
  await act(async () => {});
  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  expect(
    await screen.findByRole("heading", { level: 1, name: "Attention" }),
  ).toBeTruthy();
});

test("Files opens from the command palette without replacing ticket views", async () => {
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  await screen.findByRole("navigation", { name: "Context" });
  await openFiles();
  const files = await screen.findByRole("region", { name: "Files" });
  expect(within(files).getByRole("heading", { name: "Files" })).toBeTruthy();
  // An empty library says so, with no search over nothing (P9).
  expect(await within(files).findByText("No files yet")).toBeTruthy();
  expect(screen.queryByRole("searchbox", { name: "Search files" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /^All tickets/ }));
  expect(screen.queryByRole("region", { name: "Files" })).toBeNull();
});

test("Storage settings opens worktrees and the upload settings", async () => {
  const storage: StorageSnapshot = {
    rows: [],
    bytes: 0,
    reclaimable_bytes: 0,
    unmeasured: 0,
  };
  bridge.invoke.mockImplementation((command, args) =>
    command === "storage_snapshot" ? storage : bridgeDefault(command, args),
  );
  render(<App />);
  await openFiles();
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "More library actions" }),
    { key: "Enter" },
  );
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Storage settings" }),
  );
  const nav = await screen.findByRole("navigation", {
    name: "Settings sections",
  });
  expect(nav.querySelector("[aria-current=page]")?.textContent).toContain(
    "Storage",
  );
  expect(
    await screen.findByText("No worktrees or Chat folders yet."),
  ).toBeTruthy();
  expect(bridge.invoke).toHaveBeenCalledWith("storage_snapshot", undefined);
  const uploads = screen.getByRole("radiogroup", { name: "New attachments" });
  expect(
    await within(uploads).findByRole("radio", {
      name: /^This computer/,
      checked: true,
    }),
  ).toBeTruthy();
});

test("refreshes clean content and preserves a draft when saved content changes", async () => {
  vi.useFakeTimers();
  let saved = {
    id: "1",
    trashed: false,
    reference: "T-KQ1",
    title: "First",
    body: "Old",
    status: "Todo",
    tags: [],
    project_id: null,
    plan_id: null,
    availability: "Ready",
    prerequisites: [],
    parent: null,
    children: [],
  };
  bridge.invoke.mockImplementation(
    async (command: string, args?: { patch?: { title?: string } }) => {
      if (command === "list_projects" || command === "list_plans") return [];
      if (command === "activity_feed") return [];
      if (command === "find_tickets") return [saved];
      if (command === "count_tickets" || command === "workspace_status_columns")
        return bridgeDefault(command);
      if (command === "show_ticket") return saved;
      if (command === "ticket_history") return [];
      if (command === "change_ticket" && args?.patch?.title) {
        saved = { ...saved, title: args.patch.title };
        return saved;
      }
      throw new Error("unexpected write");
    },
  );
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("button", { name: /First/ }));
  saved = { ...saved, title: "External" };
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "External",
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1900);
  });
  fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
    target: { value: "My draft" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Expand ticket" }));
  expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "My draft",
  );
  fireEvent.click(screen.getByRole("button", { name: "Back to All tickets" }));
  expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "My draft",
  );
  saved = { ...saved, title: "Another change" };
  await act(async () => {
    await vi.advanceTimersByTimeAsync(100);
  });
  expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "My draft",
  );
  expect(screen.getByText(/saved title changed/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Use saved text" }));
  fireEvent.click(screen.getByRole("button", { name: "Discard draft" }));
  expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "Another change",
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1900);
  });
  fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
    target: { value: "Overwrite" },
  });
  saved = { ...saved, title: "External again" };
  await act(async () => {
    await vi.advanceTimersByTimeAsync(100);
  });
  fireEvent.click(screen.getByRole("button", { name: "Keep my draft" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(500);
  });
  expect(saved.title).toBe("Overwrite");
});

test("opens a related ticket outside the filtered list and preserves drafts when switching", async () => {
  vi.useFakeTimers();
  const ticket = (
    id: string,
    title: string,
  ): import("@/lib/api/client").Ticket => ({
    id,
    reference: `T-KQ${id}`,
    title,
    body: "",
    status: "Todo",
    trashed: false,
    tags: [],
    project_id: null,
    plan_id: null,
    availability: "Ready",
    prerequisites: [],
    parent: null,
    children: [],
  });
  let listVisible = true;
  const first = ticket("1", "First");
  const second = ticket("2", "Second");
  first.children = [
    { reference: second.reference, title: second.title, trashed: false },
  ];
  bridge.invoke.mockImplementation(
    async (command: string, args?: { reference?: string }) => {
      if (
        command === "list_projects" ||
        command === "list_plans" ||
        command === "activity_feed" ||
        command === "ticket_history"
      )
        return [];
      if (command === "change_ticket")
        throw { code: "failed", message: "Keep draft for this test" };
      if (command === "find_tickets") return listVisible ? [first] : [];
      if (command === "show_ticket")
        return args?.reference === first.reference ? first : second;
      if (command === "contextual_relationships") {
        const empty = { items: [], next_offset: null };
        return {
          relationships: {
            parent: null,
            children_progress: {
              total: args?.reference === first.reference ? 1 : 0,
              done: 0,
            },
            children:
              args?.reference === first.reference
                ? {
                    items: [
                      {
                        reference: second.reference,
                        title: { text: second.title },
                        status: "Todo",
                        trashed: false,
                        unresolved: true,
                      },
                    ],
                    next_offset: null,
                  }
                : empty,
            prerequisites: empty,
            blocking: empty,
            related: empty,
            discovered_while: empty,
            discoveries: empty,
            duplicate_of: null,
            duplicates: empty,
          },
        };
      }
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("button", { name: /First/ }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
    target: { value: "Unfinished title" },
  });
  listVisible = false;
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "Unfinished title",
  );
  expect(screen.getByLabelText("Not in the current results")).toBeTruthy();
  listVisible = true;
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.keyDown(document.body, { key: "r" });
  await act(async () => {
    await vi.dynamicImportSettled();
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("button", { name: "Edit Markdown source" }));
  fireEvent.change(screen.getByRole("textbox", { name: "New update source" }), {
    target: { value: "Unfinished note" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Second" }), {
    metaKey: true,
  });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "Second",
  );
  fireEvent.click(screen.getByRole("button", { name: /First/ }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(
    screen.getByRole("textbox", { name: "New update source" }),
  ).toHaveProperty("value", "Unfinished note");
});

test("retains project drafts and clears filters when navigating scopes", async () => {
  bridge.invoke.mockImplementation(
    async (command: string, args?: { id?: string }) => {
      if (command === "list_plans")
        return [{ id: "e1", name: "Old plan", archived: true }];
      // One unfiltered ticket: an empty workspace offers no Filters (P9).
      if (command === "find_tickets") return unfilteredOnly(args);
      if (command === "list_projects") return [];
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  expect(screen.queryByRole("button", { name: "Old plan" })).toBeNull();
  fireEvent.click(await screen.findByRole("button", { name: "Projects" }));
  fireEvent.click(await screen.findByRole("button", { name: "New project" }));
  fireEvent.change(screen.getByRole("textbox", { name: "Name" }), {
    target: { value: "Draft" },
  });
  // Escape closes the dialog without discarding the draft.
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  expect(
    screen.queryByRole("navigation", { name: "Workspace views" }),
  ).toBeNull();
  expect(
    await screen.findByRole("navigation", { name: "Settings sections" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Back to Projects" }));
  fireEvent.click(await screen.findByRole("button", { name: "New project" }));
  expect(screen.getByRole("textbox", { name: "Name" })).toHaveProperty(
    "value",
    "Draft",
  );
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
  fireEvent.click(
    within(
      screen.getByRole("navigation", { name: "Workspace views" }),
    ).getByRole("button", { name: "All tickets" }),
  );
  await chooseFilter("Status", "Todo");
  expect(
    screen.getByRole("button", { name: "Filters, 1 active" }),
  ).toBeTruthy();
  fireEvent.click(
    within(
      screen.getByRole("navigation", { name: "Workspace views" }),
    ).getByRole("button", { name: "All tickets" }),
  );
  expect(await screen.findByRole("button", { name: "Filters" })).toBeTruthy();
});

test("an idle workspace costs one token poll per tick and refetches only when the token moves", async () => {
  vi.useFakeTimers();
  let token = 1;
  bridge.token.next = () => token;
  const calls: string[] = [];
  bridge.invoke.mockImplementation(async (command: string) => {
    calls.push(command);
    return command === "count_tickets" ? bridgeDefault(command) : [];
  });
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const loaded = calls.length;
  const listed = () => calls.filter((c) => c === "find_tickets").length;
  expect(listed()).toBe(1);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(10_000);
  });
  // Ten idle seconds: no view fetched anything, only the token was polled.
  expect(calls.length).toBe(loaded);
  token = 2;
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(listed()).toBe(2);
  bridge.token.next = () => ++viewportState.tokenCalls;
});

test("lists No project after the named projects and shows a quiet hint with nothing selected", async () => {
  vi.useFakeTimers();
  bridge.invoke.mockImplementation(
    async (command: string, args?: { id?: string }) => {
      if (command === "list_projects")
        return [{ id: "p1", name: "Billing API", path: "/b", paths: ["/b"] }];
      if (command === "sidebar_counts")
        return {
          unread_inbox: 0,
          ready: 0,
          in_progress: 0,
          has_projectless_tickets: true,
        };
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const scopes = within(
    screen.getByRole("navigation", { name: "Project scopes" }),
  ).getAllByRole("button");
  expect(
    scopes
      .filter((item) => item.dataset.slot === "sidebar-menu-button")
      .map((item) => item.textContent?.trim()),
  ).toEqual(["Billing API", "No project"]);
  expect(screen.queryByText("Unlinked")).toBeNull();
  expect(screen.getByText("Select a ticket to read it here")).toBeTruthy();
});

test("the project names are sidebar labels, so the rail's fade and the unfold's hold reach them", async () => {
  vi.useFakeTimers();
  bridge.invoke.mockImplementation(
    async (command: string, args?: { id?: string }) =>
      command === "list_projects"
        ? [{ id: "p1", name: "Billing API", path: "/b", paths: ["/b"] }]
        : bridgeDefault(command, args),
  );
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const names = within(
    screen.getByRole("navigation", { name: "Project scopes" }),
  ).getAllByRole("button");
  for (const row of names.filter(
    (item) => item.dataset.slot === "sidebar-menu-button",
  ))
    expect(row.querySelector(".sidebar-label")?.textContent).toBe(
      row.textContent?.trim(),
    );
});

test("changing the scope drops an open ticket that is outside it", async () => {
  vi.useFakeTimers();
  const ticket = {
    id: "1",
    reference: "T-KQ1",
    title: "First",
    body: "",
    status: "Todo",
    trashed: false,
    tags: [],
    project_id: null,
    plan_id: null,
    availability: "Ready",
    prerequisites: [],
    parent: null,
    children: [],
  };
  let scoped = false;
  bridge.invoke.mockImplementation(
    async (command: string, args?: { id?: string }) => {
      if (command === "list_projects")
        return [{ id: "p1", name: "Billing API", path: "/b", paths: ["/b"] }];
      if (command === "find_tickets") return scoped ? [] : [ticket];
      if (command === "show_ticket") return ticket;
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("button", { name: /First/ }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByRole("textbox", { name: "Title" })).toBeTruthy();
  scoped = true;
  fireEvent.click(
    within(
      screen.getByRole("navigation", { name: "Project scopes" }),
    ).getByRole("button", { name: "Billing API" }),
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.queryByRole("textbox", { name: "Title" })).toBeNull();
  expect(screen.queryByLabelText("Not in the current results")).toBeNull();
});

test("new ticket dialog focuses title and restores focus on Escape", async () => {
  vi.useFakeTimers();
  bridge.invoke.mockImplementation(async (command: string) =>
    command === "count_tickets" ? bridgeDefault(command) : [],
  );
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  // The sidebar's menu, then the first-run empty state's own New ticket.
  for (const index of [0, 1]) {
    const trigger = screen.getAllByRole("button", { name: "New ticket" })[
      index
    ]!;
    trigger.focus();
    if (index === 0) await openNewTicket(trigger);
    else fireEvent.click(trigger);
    expect(screen.getByRole("dialog", { name: "New ticket" })).toBeTruthy();
    expect(document.activeElement).toBe(
      screen.getByRole("textbox", { name: "Title" }),
    );
    fireEvent.keyDown(document, { key: "Escape" });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.activeElement).toBe(trigger);
  }
});

test("choosing New ticket closes the New ticket tooltip", async () => {
  vi.useFakeTimers();
  bridge.invoke.mockImplementation(async (command: string) =>
    command === "count_tickets" ? bridgeDefault(command) : [],
  );
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const trigger = sidebarNewTicket();
  fireEvent.keyDown(document.body, { key: "Tab" });
  trigger.focus();
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.queryAllByRole("tooltip").length).toBeGreaterThan(0);
  await openNewTicket(trigger);
  expect(screen.getByRole("dialog", { name: "New ticket" })).toBeTruthy();
  expect(screen.queryAllByRole("tooltip")).toHaveLength(0);
});

test("first run shows the title and one New ticket action, no tools over nothing", async () => {
  vi.useFakeTimers();
  bridge.invoke.mockImplementation(async (command: string) =>
    command === "count_tickets" ? bridgeDefault(command) : [],
  );
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  // The ticket list's header; hidden views (Documents) keep theirs mounted.
  const header = document
    .getElementById("tickets-heading")!
    .closest<HTMLElement>('[data-slot="pane-header"]')!;
  expect(within(header).getByRole("heading").textContent).toBe("All tickets");
  // S20: no count, Refresh, Filters or Display act on an empty workspace.
  expect(within(header).queryAllByRole("button")).toHaveLength(0);
  expect(header.querySelector('[data-slot="count"]')).toBeNull();
  const action = screen.getAllByRole("button", { name: "New ticket" })[1]!;
  expect(action.getAttribute("aria-keyshortcuts")).toBe("C");
});

test('the first-run guide stays until the list holds the first ticket, so "No tickets yet" never shows in between', async () => {
  // The workspace counts the ticket (and the new ticket opens) before the list
  // has read it; the test holds the list's answer back.
  let created = false;
  let listed = false;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "find_tickets") return listed ? [bulkTicket(1)] : [];
      if (command === "create_ticket") {
        created = true;
        return bulkTicket(1);
      }
      if (command === "show_ticket") return bulkTicket(1);
      if (command === "workspace_info")
        return {
          ...((await bridgeDefault(command)) as object),
          tickets: created ? 1 : 0,
        };
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  const guide = await screen.findByRole("region", {
    name: "Your workspace is ready",
  });
  // The list stays mounted behind \`hidden\` while the guide is up.
  const emptyShown = () => {
    const empty = screen.queryByText("No tickets yet");
    return empty !== null && empty.closest("[hidden]") === null;
  };
  fireEvent.click(within(guide).getByRole("button", { name: /New ticket/ }));
  fireEvent.change(await screen.findByRole("textbox", { name: "Title" }), {
    target: { value: "First" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
  await vi.waitFor(() => expect(created).toBe(true));
  // Let the workspace's own reads catch up while the list has not.
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 300));
  });
  expect(
    screen.queryByRole("region", { name: "Your workspace is ready" }),
  ).not.toBeNull();
  expect(emptyShown()).toBe(false);
  // The list holds the ticket: the guide goes, the row is there.
  listed = true;
  fireEvent.focus(window);
  await screen.findByRole("button", { name: /First/ }, { timeout: 5000 });
  expect(
    screen.queryByRole("region", { name: "Your workspace is ready" }),
  ).toBeNull();
  expect(emptyShown()).toBe(false);
});

test('a new Workspace shows neither placeholders nor "No tickets yet" while it is still unknown, only the guide', async () => {
  // The list's own read finishes (nothing in it) before the Workspace says how
  // many tickets it has; in between the list must show nothing of its own.
  let release = () => {};
  const infoRead = new Promise<void>((resolve) => (release = resolve));
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "workspace_info") await infoRead;
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  const onShow = (text: string | RegExp) => {
    const found = screen.queryAllByText(text);
    return found.some((node) => node.closest("[hidden]") === null);
  };
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 300));
  });
  expect(onShow("No tickets yet")).toBe(false);
  expect(onShow("Loading tickets…")).toBe(false);
  expect(
    screen.queryByRole("region", { name: "Your workspace is ready" }),
  ).toBeNull();
  release();
  await screen.findByRole("region", { name: "Your workspace is ready" });
  expect(onShow("No tickets yet")).toBe(false);
});

test("Files opens from Context and retains the selected preview through Workspace navigation", async () => {
  const user = userEvent.setup();
  const file = {
    id: "login-file",
    display_name: "login-form.html",
    original_filename: "login-form.html",
    size_bytes: 17,
    kind: "local_snapshot",
    locator: "fixture/login",
    added_at: "2026-11-14T10:46:00Z",
  };
  mockFileViewReads((command: string, args?: object) => {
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
        text_excerpt: { text: "Login preview", truncated: false },
        usage: { total: 0, legacy_drafts_pending: false, entries: [] },
      };
    return bridgeDefault(command, args);
  }, bridge.invoke);
  render(<App />);
  // Settings replaces the sidebar. Resolve its current controls on every visit.
  const openFromContext = async () => {
    const context = within(
      await screen.findByRole("navigation", { name: "Context" }),
    );
    const row = context.getByRole("button", { name: "Files" });
    await user.click(row);
    expect(row.getAttribute("aria-current")).toBe("page");
  };
  await openFromContext();
  // Shell SH-21: it said "Back to tickets" whatever the origin.
  await user.click(screen.getByRole("button", { name: "Settings" }));
  await user.click(
    await screen.findByRole("button", { name: "Back to Files" }),
  );
  await user.click(await screen.findByRole("radio", { name: "Recent" }));
  await user.click(
    await screen.findByRole("button", { name: "login-form.html" }),
  );
  await screen.findByText("Login preview");
  const fileMenu = await screen.findByRole("button", {
    name: "More actions for login-form.html",
  });
  fireEvent.keyDown(fileMenu, { key: "Enter" });
  fireEvent.click(await screen.findByRole("menuitem", { name: "Rename…" }));
  expect(
    await screen.findByRole("textbox", { name: "Display name" }),
  ).toBeTruthy();
  await user.click(screen.getByRole("button", { name: "Cancel" }));
  await screen.findByRole("region", { name: "login-form.html" });

  await user.click(screen.getByRole("button", { name: /^All tickets/ }));
  expect(screen.queryByRole("region", { name: "login-form.html" })).toBeNull();
  await openFromContext();
  const previewPane = await screen.findByRole("region", {
    name: "login-form.html",
  });
  expect(within(previewPane).getByText("Login preview")).toBeTruthy();
  fireEvent.scroll(document.querySelector(".attachment-list-scroll")!, {
    target: { scrollTop: 120 },
  });

  await user.click(screen.getByRole("button", { name: "Settings" }));
  // With a record open it names the record, not the destination.
  await user.click(
    await screen.findByRole("button", { name: "Back to login-form.html" }),
  );

  expect(
    screen.getByRole("radio", { name: "Recent" }).getAttribute("aria-checked"),
  ).toBe("true");
  expect(
    await screen.findByRole("region", { name: "login-form.html" }),
  ).toBeTruthy();
  await vi.waitFor(() =>
    expect(document.querySelector(".attachment-list-scroll")!.scrollTop).toBe(
      120,
    ),
  );
});

test("Settings' way back names the open Document, or the sidebar name of where you were", async () => {
  const user = userEvent.setup();
  const doc = {
    id: "back-doc",
    title: "Release notes",
    body: "Body",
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
  await user.click(await screen.findByRole("button", { name: "Settings" }));
  await user.click(
    await screen.findByRole("button", { name: "Back to All tickets" }),
  );
  await user.click(await screen.findByRole("button", { name: "Documents" }));
  await user.click(await screen.findByRole("button", { name: doc.title }));
  await screen.findByRole("heading", { name: doc.title });
  await user.click(screen.getByRole("button", { name: "Settings" }));
  await user.click(
    await screen.findByRole("button", { name: "Back to Release notes" }),
  );
  expect(await screen.findByRole("heading", { name: doc.title })).toBeTruthy();
});

test("Workflow opens on Workspace and Settings' way back names the Project it was opened from", async () => {
  const user = userEvent.setup();
  const project = { ...projectForRemote, id: "project-a", name: "Place A" };
  const tickets = [bulkTicket(1, { project_id: "project-a" })];
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "list_projects") return [project];
    if (command === "find_tickets") return tickets;
    return bridgeDefault(command, args);
  });
  render(<App />);
  const sidebar = within(
    await screen.findByRole("navigation", { name: "Project scopes" }),
  );
  await user.click(await sidebar.findByRole("button", { name: "Place A" }));
  await user.click(screen.getByRole("button", { name: "Settings" }));
  const sections = within(
    await screen.findByRole("navigation", { name: "Settings sections" }),
  );
  await user.click(sections.getByRole("button", { name: "Workflow" }));
  await screen.findByRole("combobox", {
    name: "Workflow settings for Workspace",
  });
  await user.click(
    await screen.findByRole("button", { name: "Back to Place A" }),
  );
  expect(
    sidebar
      .getByRole("button", { name: "Place A" })
      .getAttribute("aria-current"),
  ).toBe("page");
});

test("Workspace Workflow shortcuts open their named tab and go back to All tickets or No project", async () => {
  const user = userEvent.setup();
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "list_projects")
      return [{ ...projectForRemote, id: "project-a", name: "Place A" }];
    if (command === "find_tickets")
      return [bulkTicket(1, { project_id: null })];
    if (command === "sidebar_counts")
      return {
        unread_inbox: 0,
        ready: 0,
        in_progress: 0,
        has_projectless_tickets: true,
      };
    if (command === "workspace_statuses") return { own: false, statuses: [] };
    return bridgeDefault(command, args);
  });
  render(<App />);

  await user.click(
    await screen.findByRole("button", { name: /Display: (List|Board)/ }),
  );
  await user.click(
    await screen.findByRole("button", { name: "Workspace fields…" }),
  );
  await screen.findByText("No Workspace fields are set up.");
  expect(
    screen.getByRole("radio", { name: "Fields", checked: true }),
  ).toBeTruthy();
  await user.click(
    await screen.findByRole("button", { name: "Back to All tickets" }),
  );
  expect(
    (await screen.findByRole("button", { name: "All tickets" })).getAttribute(
      "aria-current",
    ),
  ).toBe("page");
  await user.click(await screen.findByRole("button", { name: "No project" }));
  await user.click(
    await screen.findByRole("button", { name: /Display: (List|Board)/ }),
  );
  await user.click(
    await screen.findByRole("button", { name: "Workspace workflow…" }),
  );
  const everyday = await screen.findByRole("button", { name: "Open Everyday" });
  expect(
    screen.getByRole("radio", { name: "Workflows", checked: true }),
  ).toBeTruthy();
  await user.click(everyday);
  await screen.findByText("The Workspace uses the built-in statuses.");
  await user.click(screen.getByRole("button", { name: "Back to Workflow" }));
  await user.click(
    await screen.findByRole("button", { name: "Back to No project" }),
  );
  expect(
    (await screen.findByRole("button", { name: "No project" })).getAttribute(
      "aria-current",
    ),
  ).toBe("page");
});

test("Back to a Documents step shows the Document opened there from the list", async () => {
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
  await user.click(await screen.findByRole("button", { name: /^Inbox/ }));
  await screen.findByRole("heading", { name: "Inbox" });
  await user.click(screen.getByRole("button", { name: "Documents" }));
  await user.click(await screen.findByRole("button", { name: doc.title }));
  await screen.findByRole("heading", { name: doc.title });
  await openFiles();
  await screen.findByRole("heading", { name: "Files" });
  await user.click(screen.getByRole("button", { name: "Documents" }));
  await user.click(screen.getByRole("button", { name: "Back to Documents" }));
  await screen.findByRole("button", { name: "Search Documents" });

  fireEvent.keyDown(document.body, altBack);
  await screen.findByRole("heading", { name: "Files" });
  fireEvent.keyDown(document.body, altBack);
  expect(await screen.findByRole("heading", { name: doc.title })).toBeTruthy();
});

test("Settings' way back names the open ticket and reopens it", async () => {
  const user = userEvent.setup();
  const tickets = [bulkTicket(1, { title: "Kept row" })];
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "find_tickets") return tickets;
    if (command === "show_ticket")
      return tickets.find(
        ({ reference }) =>
          reference === (args as { reference: string }).reference,
      );
    return bridgeDefault(command, args);
  });
  render(<App />);
  await user.click(await screen.findByRole("button", { name: /Kept row/ }));
  await screen.findByRole("heading", { name: tickets[0]!.reference });

  await user.click(screen.getByRole("button", { name: "Settings" }));
  await user.click(
    await screen.findByRole("button", {
      name: `Back to ${tickets[0]!.reference}`,
    }),
  );
  expect(
    await screen.findByRole("heading", { name: tickets[0]!.reference }),
  ).toBeTruthy();
});

test("C opens New ticket from anywhere, but not while typing", async () => {
  vi.useFakeTimers();
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  await openFiles();
  const search = document.createElement("input");
  document.body.append(search);
  fireEvent.keyDown(search, { key: "c" });
  expect(screen.queryByRole("dialog", { name: "New ticket" })).toBeNull();
  search.remove();
  fireEvent.keyDown(document.body, { key: "c" });
  expect(screen.getByRole("dialog", { name: "New ticket" })).toBeTruthy();
  expect(
    screen.getByRole("heading", { name: "Files", hidden: true }),
  ).toBeTruthy();
});

test("the Projects and Plans headings open their pages and mark them current", async () => {
  vi.useFakeTimers();
  bridge.invoke.mockImplementation((command: string) =>
    command === "find_tickets" ? [bulkTicket(1)] : bridgeDefault(command),
  );
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const projects = screen.getByRole("button", { name: "Projects" });
  const plans = screen.getByRole("button", { name: "Plans" });
  fireEvent.click(projects);
  expect(projects.getAttribute("aria-current")).toBe("page");
  expect(plans.getAttribute("aria-current")).toBeNull();
  fireEvent.click(plans);
  expect(plans.getAttribute("aria-current")).toBe("page");
  expect(projects.getAttribute("aria-current")).toBeNull();
});

test("New ticket opens over the current view instead of switching to Tickets", async () => {
  vi.useFakeTimers();
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  await openFiles();
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  await openNewTicket();
  expect(screen.getByRole("dialog", { name: "New ticket" })).toBeTruthy();
  // Behind the dialog, which hides the rest of the window from the tree.
  expect(
    screen.getByRole("heading", { name: "Files", hidden: true }),
  ).toBeTruthy();
});

test("a sidebar choice that could not be saved stays reported after the list loads again", async () => {
  vi.useFakeTimers();
  // One ticket: an empty workspace has no Refresh (S20).
  bridge.invoke.mockImplementation(
    async (command: string, args?: { id?: string; reference?: string }) =>
      command === "find_tickets"
        ? unfilteredOnly(args)
        : bridgeDefault(command, args),
  );
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const setItem = vi
    .spyOn(Storage.prototype, "setItem")
    .mockImplementation(() => {
      throw new Error("quota");
    });
  fireEvent.click(screen.getByRole("button", { name: "Collapse sidebar" }));
  setItem.mockRestore();
  const notice = /Couldn't save the sidebar state/;
  expect(screen.getByRole("alert").textContent).toMatch(notice);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByText(notice)).toBeTruthy();
  // A save that works clears it.
  fireEvent.click(screen.getByRole("button", { name: "Collapse sidebar" }));
  expect(screen.queryByText(notice)).toBeNull();
});

test("moves focus between ticket rows without opening them until Enter, and retains selection on refresh", async () => {
  vi.useFakeTimers();
  let tickets = [
    {
      id: "1",
      reference: "T-KQ1",
      title:
        "A very long title that remains accessible even when the list truncates it",
      body: "",
      status: "Todo",
      trashed: false,
      tags: [],
      project_id: null,
      plan_id: null,
      availability: "Ready",
      prerequisites: [],
      parent: null,
      children: [],
    },
    {
      id: "2",
      reference: "T-KQ2",
      title: "Second",
      body: "",
      status: "In progress",
      trashed: false,
      tags: [],
      project_id: null,
      plan_id: null,
      availability: null,
      prerequisites: [],
      parent: null,
      children: [],
    },
  ];
  bridge.invoke.mockImplementation(
    async (command: string, args?: { reference?: string }) => {
      if (
        [
          "list_projects",
          "list_plans",
          "activity_feed",
          "ticket_history",
        ].includes(command)
      )
        return [];
      if (command === "find_tickets") return tickets;
      if (command === "show_ticket")
        return tickets.find((ticket) => ticket.reference === args?.reference);
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  // The In progress group lists before the Todo group.
  const first = screen.getByRole("button", { name: /Second/ });
  const second = screen.getByRole("button", { name: /A very long title/ });
  first.focus();
  fireEvent.keyDown(first, { key: "ArrowDown" });
  expect(document.activeElement).toBe(second);
  expect(second.getAttribute("aria-pressed")).toBe("false");
  fireEvent.keyDown(second, { key: "Enter" });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(second.getAttribute("aria-pressed")).toBe("true");
  tickets = [{ ...tickets[0]!, status: "Done" }, tickets[1]!];
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(
    screen
      .getByRole("button", { name: /A very long title/ })
      .getAttribute("aria-pressed"),
  ).toBe("true");
  // The selected row keeps its old group while its glyph reflects saved data.
  expect(screen.getByRole("heading", { name: "Todo" })).toBeTruthy();
  expect(screen.queryByRole("heading", { name: "Done" })).toBeNull();
});

test("clears additional filters while preserving the selected Plan", async () => {
  vi.useFakeTimers();
  bridge.invoke.mockImplementation(
    async (command: string, args?: { id?: string }) => {
      if (command === "list_plans")
        return [{ id: "e1", name: "Launch", archived: false }];
      if (command === "list_projects" || command === "find_tickets") return [];
      if (command === "show_plan") {
        const view = bridgeDefault(command, args) as { plan: object };
        return { ...view, plan: { ...view.plan, name: "Launch" } };
      }
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("button", { name: "Launch" }));
  await chooseFilter("Status", "Todo");
  expect(
    screen.getByRole("button", { name: "Remove Status filter" }),
  ).toBeTruthy();
  fireEvent.click(screen.getAllByRole("button", { name: "Clear filters" })[0]!);
  expect(screen.getByRole("heading", { name: "Launch" })).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Remove Status filter" }),
  ).toBeNull();
});

test("multiple tag filters count as one active dimension and clear together", async () => {
  vi.useFakeTimers();
  bridge.invoke.mockImplementation((command: string, args?: unknown) => {
    if (command === "find_tickets") return unfilteredOnly(args);
    if (command === "ticket_tag_vocabulary")
      return tagVocabularyFixture("bug", "ui");
    return bridgeDefault(command);
  });
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  await chooseFilter("Tags", "bug");
  await chooseFilter("Tags", "ui");
  expect(
    screen.getByRole("button", { name: "Filters, 1 active" }),
  ).toBeTruthy();
  expect(screen.getByLabelText("Active filters").textContent).toContain(
    "Tagsbug and ui",
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(10);
  });
  expect(screen.getByText("No tickets match these filters")).toBeTruthy();
  fireEvent.click(screen.getAllByRole("button", { name: "Clear filters" })[0]!);
  expect(screen.queryByLabelText("Active filters")).toBeNull();
});

test("a filter applies live and counts N of M beside the title", async () => {
  vi.useFakeTimers();
  bridge.invoke.mockImplementation(
    async (command: string, args?: { filter?: { status: string | null } }) => {
      if (command === "count_tickets")
        return {
          ...(bridgeDefault(command) as object),
          total: args?.filter?.status ? 3 : 7,
        };
      return bridgeDefault(command);
    },
  );
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  await chooseFilter("Status", "Todo");
  await act(async () => {
    await vi.advanceTimersByTimeAsync(10);
  });
  // The count sits beside the title, not in the constraint row.
  expect(screen.getByLabelText("Active filters").textContent).not.toContain(
    "of 7",
  );
  expect(
    screen.getByRole("heading", { name: "All tickets" }).parentElement!
      .textContent,
  ).toContain("3 of 7");
  // Choosing a value closes the menu; nothing docks over the detail pane.
  expect(screen.queryByRole("menu")).toBeNull();
});

test("preserves a creation draft when submission fails and the dialog is reopened", async () => {
  await import("@/features/markdown/MarkdownEditor");
  vi.useFakeTimers();
  bridge.invoke.mockImplementation(
    async (command: string, args?: { id?: string }) => {
      if (command === "list_projects")
        return [
          {
            id: "p",
            name: "Desktop app",
            path: "/workspace",
            paths: ["/workspace"],
          },
        ];
      if (["list_plans", "find_tickets", "search_tags"].includes(command))
        return [];
      if (command === "create_ticket") throw new Error("Creation failed");
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("button", { name: "Desktop app" }));
  await openNewTicket();
  fireEvent.change(screen.getByLabelText("Title"), {
    target: { value: "Draft ticket" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Edit Markdown source" }));
  fireEvent.change(
    screen.getByRole("textbox", { name: "Description source" }),
    {
      target: { value: "Draft body" },
    },
  );
  fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
  await act(async () => {});
  expect(screen.getByRole("alert").textContent).toContain(
    "Couldn't confirm the new ticket",
  );
  expect(bridge.invoke).toHaveBeenCalledWith(
    "create_ticket",
    expect.objectContaining({
      title: "Draft ticket",
      body: "Draft body",
      status: "Todo",
      projectId: "p",
      planId: null,
      tags: [],
    }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  await openNewTicket();
  fireEvent.click(screen.getByRole("button", { name: "Edit Markdown source" }));
  expect(
    screen.getByRole("textbox", { name: "Description source" }),
  ).toHaveProperty("value", "Draft body");
});

test("keeps ticket rows mounted while a filter refresh is pending", async () => {
  vi.useFakeTimers();
  const ticket = {
    id: "1",
    reference: "T-KQ1",
    title: "First",
    body: "",
    status: "Todo",
    trashed: false,
    tags: ["bug"],
    project_id: null,
    plan_id: null,
    availability: "Ready",
    prerequisites: [],
    parent: null,
    children: [],
  };
  let resolveRefresh: ((value: unknown) => void) | undefined;
  let calls = 0;
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "find_tickets") {
      if (calls++ === 0) return [ticket];
      return new Promise((resolve) => {
        resolveRefresh = resolve;
      });
    }
    if (command === "show_ticket") return ticket;
    return command === "count_tickets" ? bridgeDefault(command) : [];
  });
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const row = screen.getByRole("button", { name: /First/ });
  fireEvent.click(row);
  await chooseFilter("Status", "Todo");
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByRole("button", { name: /First/ })).toBe(row);
  await act(async () => {
    resolveRefresh?.([ticket]);
  });
  expect(screen.getByRole("button", { name: /First/ })).toBe(row);
  expect(row.getAttribute("aria-pressed")).toBe("true");
});

test("moves focus to the visible pane when expanding and returning", async () => {
  vi.useFakeTimers();
  const ticket = {
    id: "1",
    reference: "T-KQ1",
    title: "First",
    body: "",
    status: "Todo",
    trashed: false,
    tags: [],
    project_id: null,
    plan_id: null,
    availability: "Ready",
    prerequisites: [],
    parent: null,
    children: [],
  };
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "find_tickets") return [ticket];
    if (command === "show_ticket") return ticket;
    return command === "count_tickets" ? bridgeDefault(command) : [];
  });
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const row = screen.getByRole("button", { name: /First/ });
  fireEvent.click(row);
  const expand = screen.getByRole("button", { name: "Expand ticket" });
  expand.focus();
  fireEvent.click(expand);
  expect(document.activeElement).toBe(
    screen.getByRole("heading", { name: "T-KQ1" }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Back to All tickets" }));
  expect(document.activeElement).toBe(row);
});

test("moves focus into the ticket on narrow screens and back to the row", async () => {
  vi.useFakeTimers();
  viewportState.narrowViewport = true;
  const ticket = {
    id: "1",
    reference: "T-KQ1",
    title: "First",
    body: "",
    status: "Todo",
    trashed: false,
    tags: [],
    project_id: null,
    plan_id: null,
    availability: "Ready",
    prerequisites: [],
    parent: null,
    children: [],
  };
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "find_tickets") return [ticket];
    if (command === "show_ticket") return ticket;
    return command === "count_tickets" ? bridgeDefault(command) : [];
  });
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const row = screen.getByRole("button", { name: /First/ });
  row.focus();
  fireEvent.keyDown(row, { key: "Enter" });
  expect(document.activeElement).toBe(
    screen.getByRole("heading", { name: "T-KQ1" }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Back to All tickets" }));
  expect(document.activeElement).toBe(row);
});

test.each(["split", "expanded", "beside", "narrow"])(
  "closing %s ticket details restores focus to the just-viewed row",
  async (mode) => {
    viewportState.narrowViewport = mode === "narrow";
    const tickets = [bulkTicket(1), bulkTicket(2)];
    await renderBulk({
      find_tickets: () => tickets,
      show_ticket: ({ reference }: { reference: string }) =>
        tickets.find((ticket) => ticket.reference === reference),
    });
    const first = screen.getByRole("button", { name: /First/ });
    first.focus();
    fireEvent.keyDown(first, { key: "ArrowDown" });
    const second = screen.getByRole("button", { name: /Second/ });
    expect(document.activeElement).toBe(second);
    fireEvent.keyDown(second, { key: "Enter" });
    await act(async () => {});
    if (mode === "expanded" || mode === "beside") {
      fireEvent.click(screen.getByRole("button", { name: "Expand ticket" }));
      if (mode === "beside")
        fireEvent.click(
          screen.getByRole("button", { name: "Show beside the list" }),
        );
    }
    const close = screen.getByRole("button", { name: "Close ticket details" });
    close.focus();
    fireEvent.click(close);
    expect(screen.queryByRole("textbox", { name: "Title" })).toBeNull();
    expect(document.activeElement).toBe(second);
    expect(second.getAttribute("aria-pressed")).toBe("false");
  },
);

async function openBesideFromChip(width: number | null) {
  viewportState.workspaceWidth = width;
  const tickets = [
    bulkTicket(1, { body: "See [T-KQ2](ticketd://ticket/T-KQ2)" }),
    bulkTicket(2),
  ];
  await renderBulk({
    find_tickets: () => tickets,
    count_tickets: counted({ todo: 2 }),
    show_ticket: ({ reference }: { reference: string }) =>
      tickets.find((ticket) => ticket.reference === reference),
  });
  fireEvent.click(screen.getByRole("button", { name: /First/ }));
  await act(async () => {});
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const chip = screen.getByRole("button", { name: /^T-KQ2/ });
  fireEvent.contextMenu(chip);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("menuitem", { name: "Open beside" }));
  await act(async () => {});
  const panes = [...document.querySelectorAll<HTMLElement>(".ticket-detail")];
  return { panes, chip };
}

test("Open beside opens the ticket in a new pane to the right, with the full header", async () => {
  const { panes } = await openBesideFromChip(null);
  expect(panes).toHaveLength(2);
  const [read, beside] = panes as [HTMLElement, HTMLElement];
  // The ticket being read stays first; the new pane follows it.
  expect(within(read).getByRole("heading", { name: "T-KQ1" })).toBeTruthy();
  expect(within(beside).getByRole("heading", { name: "T-KQ2" })).toBeTruthy();
  expect(document.querySelectorAll("#detail-heading")).toHaveLength(1);
  const readLabel = read.getAttribute("aria-labelledby");
  const besideLabel = beside.getAttribute("aria-labelledby");
  expect(readLabel).toBe("detail-heading");
  expect(besideLabel).toBeTruthy();
  expect(besideLabel).not.toBe(readLabel);
  expect(within(beside).getByRole("heading", { name: "T-KQ2" }).id).toBe(
    besideLabel,
  );
  expect(read.compareDocumentPosition(beside)).toBe(
    Node.DOCUMENT_POSITION_FOLLOWING,
  );
  expect(beside.closest("#beside")).toBeTruthy();
  expect(read.closest("#detail")).toBeTruthy();
  // The list is still there on the left.
  expect(screen.getByRole("button", { name: /First/ })).toBeTruthy();
  const header = within(beside);
  expect(header.getByRole("button", { name: /^Back to T-KQ1/ })).toBeTruthy();
  expect(header.getByRole("button", { name: "Copy reference" })).toBeTruthy();
  expect(header.getByText("2 of 2 todo")).toBeTruthy();
  expect(header.getByRole("button", { name: "Ticket actions" })).toBeTruthy();
  expect(header.getByRole("button", { name: "Expand ticket" })).toBeTruthy();
  expect(
    header.getByRole("button", { name: "Close ticket details" }),
  ).toBeTruthy();
  // It is not a second walk through the list.
  expect(header.queryByRole("button", { name: "Next ticket" })).toBeNull();
});

test("Back and Close on the new pane close it and leave the ticket being read", async () => {
  for (const name of [/^Back to T-KQ1/, "Close ticket details"]) {
    const { panes } = await openBesideFromChip(null);
    fireEvent.click(
      within(panes[1] as HTMLElement).getByRole("button", { name }),
    );
    await act(async () => {});
    expect(document.querySelectorAll(".ticket-detail")).toHaveLength(1);
    expect(screen.getByRole("heading", { name: "T-KQ1" })).toBeTruthy();
    cleanup();
    bridge.invoke.mockReset();
  }
});

test("Open beside in a window that fits two tickets steps the list aside", async () => {
  const { panes } = await openBesideFromChip(1000);
  expect(panes).toHaveLength(2);
  expect(
    document
      .querySelector(".ticket-workspace")
      ?.getAttribute("data-ticket-beside"),
  ).toBe("two");
});

test("Open beside works from an expanded ticket and Escape closes only the beside pane", async () => {
  viewportState.workspaceWidth = 1400;
  const tickets = [
    bulkTicket(1, { body: "See [T-KQ2](ticketd://ticket/T-KQ2)" }),
    bulkTicket(2),
  ];
  await renderBulk({
    find_tickets: () => tickets,
    count_tickets: counted({ todo: 2 }),
    show_ticket: ({ reference }: { reference: string }) =>
      tickets.find((ticket) => ticket.reference === reference),
  });
  fireEvent.click(screen.getByRole("button", { name: /First/ }));
  await act(async () => {});
  fireEvent.click(screen.getByRole("button", { name: "Expand ticket" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const workspace = document.querySelector(".ticket-workspace");
  expect(workspace?.classList.contains("expanded")).toBe(true);
  const chip = screen.getByRole("button", { name: /^T-KQ2/ });
  fireEvent.contextMenu(chip);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("menuitem", { name: "Open beside" }));
  await act(async () => {});
  expect(document.querySelectorAll(".ticket-detail")).toHaveLength(2);
  expect(workspace?.getAttribute("data-ticket-beside")).toBe("two");
  fireEvent.keyDown(document.activeElement ?? document.body, {
    key: "Escape",
  });
  await act(async () => {});
  expect(document.querySelectorAll(".ticket-detail")).toHaveLength(1);
  expect(screen.getByRole("heading", { name: "T-KQ1" })).toBeTruthy();
  expect(workspace?.classList.contains("expanded")).toBe(true);
});

test("closing or switching away from the primary ticket clears besideTicket", async () => {
  const tickets = [
    bulkTicket(1, { body: "See [T-KQ2](ticketd://ticket/T-KQ2)" }),
    bulkTicket(2),
    bulkTicket(3, { title: "Third" }),
  ];
  await renderBulk({
    find_tickets: () => tickets,
    count_tickets: counted({ todo: 3 }),
    show_ticket: ({ reference }: { reference: string }) =>
      tickets.find((ticket) => ticket.reference === reference),
  });
  fireEvent.click(screen.getByRole("button", { name: /First/ }));
  await act(async () => {});
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.contextMenu(screen.getByRole("button", { name: /^T-KQ2/ }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("menuitem", { name: "Open beside" }));
  await act(async () => {});
  expect(document.querySelectorAll(".ticket-detail")).toHaveLength(2);

  // Selecting the ticket already open beside closes #beside rather than duplicating it.
  fireEvent.click(screen.getByRole("button", { name: /Second/ }));
  await act(async () => {});
  expect(document.querySelectorAll(".ticket-detail")).toHaveLength(1);
  expect(screen.getByRole("heading", { name: "T-KQ2" })).toBeTruthy();

  // Re-open beside from T-KQ1, then close the primary ticket: T-KQ3 later opens alone.
  fireEvent.click(screen.getByRole("button", { name: /First/ }));
  await act(async () => {});
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.contextMenu(screen.getByRole("button", { name: /^T-KQ2/ }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("menuitem", { name: "Open beside" }));
  await act(async () => {});
  expect(document.querySelectorAll(".ticket-detail")).toHaveLength(2);
  fireEvent.click(
    within(document.querySelector("#detail") as HTMLElement).getByRole(
      "button",
      { name: "Close ticket details" },
    ),
  );
  await act(async () => {});
  expect(document.querySelector("#beside")).toBeNull();
  expect(document.querySelectorAll(".ticket-detail")).toHaveLength(1);
  expect(screen.queryByRole("heading", { name: "T-KQ2" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /Third/ }));
  await act(async () => {});
  expect(document.querySelector("#beside")).toBeNull();
  expect(document.querySelectorAll(".ticket-detail")).toHaveLength(1);
  expect(screen.getByRole("heading", { name: "T-KQ3" })).toBeTruthy();
  expect(screen.queryByRole("heading", { name: "T-KQ2" })).toBeNull();
});

test("keyboard opens the Board preview and returns to the same card after reading", async () => {
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ theme: "system", ticketLayout: "board" }),
  );
  const ticket = bulkTicket(2, { body: "Check the receipt." });
  await renderBulk({
    find_tickets: ({ filter }: { filter?: { status?: string } } = {}) =>
      !filter?.status || filter.status === "Todo" ? [ticket] : [],
    count_tickets: counted({ todo: 1 }),
    show_ticket: () => ticket,
  });
  const board = screen.getByRole("region", { name: "Ticket status board" });
  const card = within(board).getByRole("button", { name: /T-KQ2.*Second/ });
  card.focus();
  fireEvent.click(card, { detail: 0 });
  await act(async () => {});
  const preview = screen.getByRole("heading", { name: "T-KQ2" });
  expect(document.activeElement).toBe(preview);
  expect(card.getAttribute("aria-pressed")).toBe("true");
  const activity = screen.getByRole("button", { name: "Show activity" });
  expect(activity.getAttribute("aria-expanded")).toBe("false");
  fireEvent.click(activity);
  expect(activity.getAttribute("aria-expanded")).toBe("true");
  fireEvent.keyDown(activity, { key: "Escape" });
  expect(activity.getAttribute("aria-expanded")).toBe("false");
  expect(document.activeElement).toBe(activity);
  fireEvent.keyDown(preview, { key: "Escape" });
  expect(document.activeElement).toBe(card);

  fireEvent.click(card, { detail: 0 });
  await act(async () => {});
  fireEvent.click(screen.getByRole("button", { name: "Open ticket" }));
  fireEvent.click(screen.getByRole("button", { name: "Back to All tickets" }));
  expect(document.activeElement).toBe(card);
  expect(card.getAttribute("aria-pressed")).toBe("true");
});

test("Open beside from a Board peek clears data-peek and closing restores it", async () => {
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ theme: "system", ticketLayout: "board" }),
  );
  const tickets = [
    bulkTicket(1, { body: "See [T-KQ2](ticketd://ticket/T-KQ2)" }),
    bulkTicket(2),
  ];
  await renderBulk({
    find_tickets: ({ filter }: { filter?: { status?: string } } = {}) =>
      filter?.status
        ? tickets.filter((ticket) => ticket.status === filter.status)
        : tickets,
    count_tickets: counted({ todo: 2 }),
    show_ticket: ({ reference }: { reference: string }) =>
      tickets.find((ticket) => ticket.reference === reference),
  });
  const board = screen.getByRole("region", { name: "Ticket status board" });
  fireEvent.click(within(board).getByRole("button", { name: /T-KQ1.*First/ }));
  await act(async () => {});
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const workspace = document.querySelector(".ticket-workspace")!;
  expect(workspace.hasAttribute("data-peek")).toBe(true);
  fireEvent.contextMenu(
    within(document.querySelector("#detail") as HTMLElement).getByRole(
      "button",
      { name: /^T-KQ2/ },
    ),
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("menuitem", { name: "Open beside" }));
  await act(async () => {});
  expect(document.querySelectorAll(".ticket-detail")).toHaveLength(2);
  expect(workspace.hasAttribute("data-peek")).toBe(false);
  expect(workspace.getAttribute("data-ticket-beside")).toBe("two");
  fireEvent.keyDown(document.activeElement ?? document.body, {
    key: "Escape",
  });
  await act(async () => {});
  expect(document.querySelector("#beside")).toBeNull();
  expect(document.querySelectorAll(".ticket-detail")).toHaveLength(1);
  expect(workspace.hasAttribute("data-peek")).toBe(true);
});

test("closing after Next restores focus to the current ticket rather than the original row", async () => {
  const tickets = [bulkTicket(1), bulkTicket(2)];
  await renderBulk({
    find_tickets: () => tickets,
    count_tickets: counted({ todo: 2 }),
    show_ticket: ({ reference }: { reference: string }) =>
      tickets.find((ticket) => ticket.reference === reference),
  });
  fireEvent.click(screen.getByRole("button", { name: /First/ }));
  await act(async () => {});
  fireEvent.click(screen.getByRole("button", { name: "Next ticket" }));
  await act(async () => {});
  expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "Second",
  );
  fireEvent.click(screen.getByRole("button", { name: "Close ticket details" }));
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: /Second/ }),
  );
});

test("closing details falls back to the list heading when the ticket has left the visible results", async () => {
  let tickets = [bulkTicket(1), bulkTicket(2)];
  const viewed = tickets[1];
  await renderBulk({
    find_tickets: () => tickets,
    show_ticket: () => viewed,
  });
  fireEvent.click(screen.getByRole("button", { name: /Second/ }));
  await act(async () => {});
  tickets = [bulkTicket(1)];
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(screen.getByRole("button", { name: /Second/ })).toBeTruthy();
  await act(async () => {
    await vi.advanceTimersByTimeAsync(3000);
  });
  expect(screen.getByRole("button", { name: /Second/ })).toBeTruthy();
  fireEvent.click(screen.getByRole("heading", { name: "All tickets" }));
  expect(screen.queryByRole("button", { name: /Second/ })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Close ticket details" }));
  expect(document.activeElement).toBe(
    screen.getByRole("heading", { name: "All tickets" }),
  );
});

test("shows attention for a reminder while another view is active and after reopening", async () => {
  vi.useFakeTimers();
  let unread = 0;
  bridge.invoke.mockImplementation(
    async (command: string, args?: { id?: string }) => {
      if (command === "sidebar_counts")
        return { unread_inbox: unread, ready: 4, in_progress: 2 };
      if (command === "find_tickets") return [bulkTicket(1)];
      if (command === "list_projects" || command === "list_plans") return [];
      return bridgeDefault(command, args);
    },
  );
  const app = render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("button", { name: "Projects" }));
  unread = 3;
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  const unreadInbox = screen.getByRole("button", { name: "Inbox, 3 unread" });
  expect(unreadInbox.querySelector('[data-tone="unread"]')).toBeTruthy();
  expect(unreadInbox.querySelector('[data-tone="attention"]')).toBeNull();
  expect(unreadInbox.querySelector(".sidebar-count")?.textContent).toBe("");
  expect(screen.getByRole("heading", { name: "Projects" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: /^Ready/ })).toBeNull();
  expect(screen.queryByRole("button", { name: /^In progress/ })).toBeNull();
  app.unmount();
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByRole("button", { name: "Inbox, 3 unread" })).toBeTruthy();
  unread = 0;
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(screen.getByRole("button", { name: "Inbox" })).toBeTruthy();
});

test("opens a ticket from the list at full width when Open tickets says so", async () => {
  vi.useFakeTimers();
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ theme: "system", openTickets: "expanded" }),
  );
  const ticket = {
    id: "1",
    reference: "T-KQ1",
    title: "First",
    body: "",
    status: "Todo",
    trashed: false,
    tags: [],
    project_id: null,
    plan_id: null,
    availability: "Ready",
    prerequisites: [],
    parent: null,
    children: [],
  };
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "find_tickets") return [ticket];
    if (command === "show_ticket") return ticket;
    return command === "count_tickets" ? bridgeDefault(command) : [];
  });
  const { container } = render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("button", { name: /First/ }));
  expect(container.querySelector(".ticket-workspace.expanded")).not.toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Back to All tickets" }));
  expect(container.querySelector(".ticket-workspace.expanded")).toBeNull();
});

test("a ticket opened from a Chat's chip opens beside it, and Escape brings the Chats list back with the draft", async () => {
  await import("@/features/chats/ChatsView");
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient, chatState } =
    await import("@/features/chats/mock-client");
  const ticket = bulkTicket(1, {
    status: "In progress",
    project_status: { id: "drafting", name: "Drafting", color: "teal" },
  });
  const link = {
    kind: "ticket" as const,
    id: ticket.id,
    reference: ticket.reference,
    title: "First",
    status: ticket.status,
  };
  const client = createMockChatClient({
    records: [link],
    chats: [
      {
        chat: chatState({
          id: "beside-chat",
          title: "Discuss the first ticket",
          links: [link],
        }),
        items: [
          {
            id: "sent-notes",
            at: "2026-12-04T10:00:00Z",
            kind: "user",
            text: "Review notes",
            delivery: "delivered",
            attachments: [
              { id: "notes", name: "notes.txt", media_type: "text/plain" },
            ],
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
  const { container } = render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  const chats = await screen.findByRole("button", { name: "Chats" });
  fireEvent.click(chats);
  fireEvent.click(
    await screen.findByRole("button", { name: /^Discuss the first ticket/ }),
  );
  const draft = (await screen.findByLabelText(
    /^Message /,
  )) as HTMLTextAreaElement;
  fireEvent.change(draft, { target: { value: "Keep this draft" } });
  fireEvent.click(await screen.findByRole("button", { name: "notes.txt" }));
  const panel = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  const notesTab = within(panel).getByRole("tab", {
    name: "notes.txt",
    selected: true,
  });
  expect(notesTab).toBeTruthy();
  // Double-click keeps notes.txt so T-KQ1 opens in its own preview tab alongside it.
  fireEvent.doubleClick(notesTab);
  expect(within(panel).getByRole("region", { name: "notes.txt" })).toBeTruthy();
  const trigger = await openLinkedTicketFromHeader("T-KQ1", "First");

  // The ticket opens as a narrow Record tab inside the Tabs panel alongside notes.txt.
  expect(
    await within(panel).findByRole("button", {
      name: "Open T-KQ1 as main view",
    }),
  ).toBeTruthy();
  const workspace = container.querySelector(".chats-workspace");
  expect(workspace?.getAttribute("data-single")).toBe("detail");
  expect(screen.getByRole("button", { name: "Expand Chat list" })).toBeTruthy();
  expect(chats.getAttribute("aria-current")).toBe("page");
  const ticketTab = within(panel).getByRole("tab", {
    name: "T-KQ1",
    selected: true,
    description: /Drafting.*Double-click or press Enter/,
  });
  expect(ticketTab.querySelector("svg")?.getAttribute("data-color")).toBe(
    "teal",
  );
  expect(
    within(panel).getByRole("tab", { name: "notes.txt", selected: false }),
  ).toBeTruthy();
  // Narrow ticket tab omits list-position / Next ticket controls while center Chat controls stay in ⋯.
  fireEvent.keyDown(screen.getByRole("button", { name: "Chat actions" }), {
    key: "Enter",
  });
  expect(
    await screen.findByRole("menuitem", { name: "Expand Chat" }),
  ).toBeTruthy();
  expect(
    await screen.findByRole("menuitem", { name: "Close Chat" }),
  ).toBeTruthy();
  fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
  expect(
    screen.queryByRole("group", { name: "Position in the list" }),
  ).toBeNull();
  expect(screen.queryByRole("button", { name: "Next ticket" })).toBeNull();
  expect(draft.value).toBe("Keep this draft");
  expect(await findChatContextTrigger()).toBe(trigger);
  const contextWhileOpen = await openChatContext();
  expect(
    within(contextWhileOpen)
      .getByRole("button", { name: "Open T-KQ1 First" })
      .getAttribute("aria-current"),
  ).toBe("true");
  fireEvent.keyDown(contextWhileOpen, { key: "Escape" });
  await waitFor(() =>
    expect(screen.queryByRole("dialog", { name: "Details" })).toBeNull(),
  );

  fireEvent.click(within(panel).getByRole("button", { name: "Close T-KQ1" }));
  expect(
    within(panel).queryByRole("button", { name: "Open T-KQ1 as main view" }),
  ).toBeNull();
  expect(workspace?.getAttribute("data-single")).toBe("detail");
  expect(chats.getAttribute("aria-current")).toBe("page");
  // The same Chat pane stays mounted: its draft was never lost, and notes.txt tab stays preserved.
  expect(draft.isConnected).toBe(true);
  expect(draft.value).toBe("Keep this draft");
  expect(within(panel).getByRole("region", { name: "notes.txt" })).toBeTruthy();
  const contextAfterClose = await openChatContext();
  expect(
    within(contextAfterClose)
      .getByRole("button", { name: "Open T-KQ1 First" })
      .getAttribute("aria-current"),
  ).toBeNull();
  fireEvent.keyDown(contextAfterClose, { key: "Escape" });
  fireEvent.click(screen.getByRole("button", { name: /^Tabs/ }));
  expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
  fireEvent.click(await screen.findByRole("button", { name: "notes.txt" }));
  expect(
    await within(
      await screen.findByRole("complementary", { name: "Tabs" }),
    ).findByRole("region", { name: "notes.txt" }),
  ).toBeTruthy();
});

test("a notification for the Chat already open beside a ticket closes the ticket and shows the Chat", async () => {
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
          id: "notified-beside",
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
  await screen.findByRole("button", { name: "Open T-KQ1 as main view" });

  act(() =>
    client.requestOpen({ chat_id: "notified-beside", retention: "active" }),
  );
  // The Chat it names stays active and reachable with its controls intact.
  fireEvent.keyDown(screen.getByRole("button", { name: "Chat actions" }), {
    key: "Enter",
  });
  expect(
    await screen.findByRole("menuitem", { name: "Close Chat" }),
  ).toBeTruthy();
});

test("narrow windows: a ticket opened from a list replaces it and its header names the list to go back to", async () => {
  viewportState.narrowViewport = true;
  const ticket = bulkTicket(1);
  bridge.invoke.mockImplementation(async (command, args) => {
    if (command === "find_tickets") return [ticket];
    if (command === "show_ticket") return ticket;
    return bridgeDefault(command, args);
  });
  const { container } = render(<App />);
  const row = await screen.findByRole("button", { name: /First/ });
  fireEvent.click(row);
  await screen.findByRole("heading", { name: "T-KQ1" });
  expect(container.querySelector(".narrow-detail")).not.toBeNull();
  // The unnamed arrow is gone: the leading slot says where Back goes.
  expect(
    screen.queryByRole("button", { name: "Return to ticket list" }),
  ).toBeNull();
  const back = screen.getByRole("button", { name: "Back to All tickets" });
  expect(back.textContent).toBe("All tickets");
  expect(back.closest('[data-slot="return-crumb"]')?.textContent).toContain(
    "/",
  );
  fireEvent.click(back);
  expect(container.querySelector(".narrow-detail")).toBeNull();
  expect(document.activeElement).toBe(row);
});

test("narrow windows: a ticket opened from a Plan's Flow replaces it and names the Flow", async () => {
  viewportState.narrowViewport = true;
  const plan = { id: "P-narrow", name: "Narrow flow", archived: false };
  const tickets = [
    bulkTicket(1, { title: "First", plan_id: plan.id, availability: "Ready" }),
    bulkTicket(2, { title: "Second", plan_id: plan.id, availability: "Ready" }),
  ];
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans") return [plan];
      if (command === "find_tickets")
        return Number(args.offset ?? 0) === 0 ? tickets : [];
      if (command === "show_plan")
        return {
          plan,
          counts: counted({ todo: 2 }),
          members: tickets,
          documents: [],
        };
      if (command === "plan_flow")
        return planFlowFixture(tickets, [["T-KQ1", "T-KQ2"], [], []]);
      if (command === "show_ticket")
        return (
          tickets.find((ticket) => ticket.reference === args.reference) ??
          tickets[0]
        );
      return bridgeDefault(command, args);
    },
  );
  const { container } = render(<App />);
  fireEvent.click(
    await screen.findByRole("button", { name: /^Open navigation/ }),
  );
  const sheet = await screen.findByRole("dialog", { name: "Navigation" });
  fireEvent.click(within(sheet).getByRole("button", { name: /^Narrow flow/ }));
  fireEvent.click(await screen.findByRole("radio", { name: "Flow" }));
  const card = await screen.findByRole("button", { name: "T-KQ2 Second" });
  fireEvent.keyDown(card, { key: "Enter" });
  await screen.findByRole("button", { name: "Open T-KQ2 as main view" });
  // Closing the tab returns to the Flow with the card still highlighted.
  fireEvent.click(screen.getByRole("button", { name: "Close T-KQ2" }));
  await vi.waitFor(() =>
    expect(
      screen.queryByRole("button", { name: "Open T-KQ2 as main view" }),
    ).toBeNull(),
  );
  expect(
    screen
      .getByRole("button", { name: "T-KQ2 Second" })
      .getAttribute("aria-pressed"),
  ).toBe("true");
  // ⌘-click promotes the ticket to full view in narrow mode.
  fireEvent.click(screen.getByRole("button", { name: "T-KQ2 Second" }), {
    metaKey: true,
  });
  expect(await screen.findByRole("heading", { name: "T-KQ2" })).toBeTruthy();
  expect(container.querySelector(".narrow-detail")).not.toBeNull();
});

test("narrow windows: a linked ticket opens in the Chat inspector and closing it restores the draft and opener", async () => {
  viewportState.narrowViewport = true;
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
          id: "narrow-chat",
          title: "Alert on-call when logins spike",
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
  fireEvent.click(
    await screen.findByRole("button", { name: /^Open navigation/ }),
  );
  const sheet = await screen.findByRole("dialog", { name: "Navigation" });
  fireEvent.click(within(sheet).getByRole("button", { name: /^Chats/ }));
  fireEvent.click(
    await screen.findByRole("button", {
      name: /^Alert on-call when logins spike/,
    }),
  );
  const toChats = await screen.findByRole("button", { name: "Back to Chats" });
  expect(toChats.textContent).toBe("Chats");
  const composer = screen.getByRole("textbox", { name: /^Message/ });
  fireEvent.change(composer, { target: { value: "Keep this draft" } });
  const chat = within(
    await screen.findByRole("region", {
      name: "Alert on-call when logins spike",
    }),
  );
  const opener = chat.getByRole("button", {
    name: "Open T-KQ1 First",
    pressed: false,
  });
  act(() => opener.focus());
  await userEvent.setup().keyboard("{Enter}");

  const tabs = await screen.findByRole("tablist", {
    name: "Tabs",
  });
  expect(
    within(tabs).getByRole("tab", { name: "T-KQ1", selected: true }),
  ).toBeTruthy();
  const panel = await screen.findByRole("tabpanel");
  expect(
    await within(panel).findByRole("button", {
      name: "Open T-KQ1 as main view",
    }),
  ).toBeTruthy();
  const close = screen.getByRole("button", {
    name: "Close T-KQ1",
  });
  act(() => close.focus());
  fireEvent.click(close);

  await waitFor(() => {
    expect(screen.queryByRole("tab", { name: "T-KQ1" })).toBeNull();
  });
  expect(
    screen.queryByRole("button", { name: "Open T-KQ1 as main view" }),
  ).toBeNull();
  expect(screen.getByRole("button", { name: "Back to Chats" })).toBe(toChats);
  expect(screen.getByRole("textbox", { name: /^Message/ })).toBe(composer);
  expect(composer).toHaveProperty("value", "Keep this draft");
  await waitFor(() => expect(document.activeElement).toBe(opener));
});

test("narrow windows: a Chat opened from the Inbox names the Inbox, and the navigation button counts what needs you there", async () => {
  viewportState.narrowViewport = true;
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient, chatState } =
    await import("@/features/chats/mock-client");
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "broke",
          title: "Failed Chat",
          activity: "failed",
        }),
        items: [],
      },
    ],
  });
  bridge.invoke.mockImplementation(bridgeDefault);
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  fireEvent.click(
    await screen.findByRole("button", {
      name: "Open navigation, 1 needs you in Inbox",
    }),
  );
  const sheet = await screen.findByRole("dialog", { name: "Navigation" });
  fireEvent.click(
    within(sheet).getByRole("button", { name: "Inbox, 1 needs you" }),
  );
  fireEvent.click(await screen.findByRole("button", { name: /^Failed Chat/ }));
  const back = await screen.findByRole("button", { name: "Back to Inbox" });
  expect(back.textContent).toBe("Inbox");
});

test("the narrow navigation trigger sits in the view's header and gets focus back when the sheet closes", async () => {
  vi.useFakeTimers();
  viewportState.narrowViewport = true;
  bridge.invoke.mockImplementation(async () => []);
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const trigger = screen.getByRole("button", { name: "Open navigation" });
  // Shell SH-16: in the header's leading slot, not a 48px bar above it.
  expect(trigger.closest('[data-slot="pane-header"]')).not.toBeNull();
  expect(document.querySelector(".shell-row")).toBeNull();
  trigger.focus();
  fireEvent.click(trigger);
  expect(screen.getByRole("dialog", { name: "Navigation" })).toBeTruthy();
  // Focus lands on a row whose rail tooltip is not mounted in the sheet, so
  // the first Escape closes the sheet (shell SH-17).
  fireEvent.keyDown(document, { key: "Escape" });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(10);
  });
  expect(screen.queryByRole("dialog", { name: "Navigation" })).toBeNull();
  expect(document.activeElement).toBe(trigger);

  fireEvent.click(trigger);
  const sheet = screen.getByRole("dialog", { name: "Navigation" });
  fireEvent.click(
    within(sheet).getByRole("button", { name: "Close navigation" }),
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(10);
  });
  expect(screen.queryByRole("dialog", { name: "Navigation" })).toBeNull();
  expect(document.activeElement).toBe(trigger);
});

test("choosing Chats in the navigation sheet focuses the new destination's navigation opener", async () => {
  viewportState.narrowViewport = true;
  bridge.invoke.mockImplementation(bridgeDefault);
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ sidebar: "open" }),
  );
  const user = userEvent.setup();
  render(<App />);

  const opener = await screen.findByRole("button", { name: "Open navigation" });
  await user.click(opener);
  const sheet = await screen.findByRole("dialog", { name: "Navigation" });
  await user.keyboard("{Shift>}{Tab}{/Shift}");
  expect(sheet.contains(document.activeElement)).toBe(true);
  await user.click(within(sheet).getByRole("button", { name: "Chats" }));

  await screen.findByRole("list", { name: "Chats" });
  expect(screen.queryByRole("dialog", { name: "Navigation" })).toBeNull();
  const nextOpener = screen.getByRole("button", { name: "Open navigation" });
  expect(nextOpener).not.toBe(opener);
  await waitFor(() => expect(document.activeElement).toBe(nextOpener));

  act(() => resizeViewport(false));
  fireEvent.click(
    within(
      screen.getByRole("navigation", { name: "Workspace views" }),
    ).getByRole("button", { name: "All tickets" }),
  );
  expect(screen.getByRole("button", { name: "Collapse sidebar" })).toBeTruthy();
});

test("narrow navigation keeps Sync status open for a backup and closes overlays in order", async () => {
  viewportState.narrowViewport = true;
  bridge.invoke.mockImplementation((command, args) =>
    command === "save_restore_point"
      ? {
          path: "/data/ticketd/restore-points/manual.sqlite3",
          kind: "manual",
          saved_at: new Date().toISOString(),
          size_bytes: 4096,
          summary: null,
          problem: null,
        }
      : bridgeDefault(command, args),
  );
  const user = userEvent.setup();
  render(<App />);
  const navigation = await screen.findByRole("button", {
    name: "Open navigation",
  });
  await user.click(navigation);
  const trigger = screen.getByRole("button", { name: /Sync status:/ });
  await user.click(trigger);
  await user.keyboard("{ArrowDown}{ArrowDown}{ArrowRight}");
  const details = screen.getByRole("region", { name: "Backups details" });
  expect(details.contains(document.activeElement)).toBe(true);
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("region", { name: "Backups details" })).toBeNull();
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Backups" }),
  );

  await user.click(screen.getByRole("button", { name: "Back up now" }));
  await waitFor(() =>
    expect(
      bridge.invoke.mock.calls.some(
        ([command]) => command === "save_restore_point",
      ),
    ).toBe(true),
  );
  screen.getByRole("button", { name: "Backups" }).focus();

  await user.keyboard("{Escape}");
  await waitFor(() => expect(document.activeElement).toBe(trigger));
  expect(screen.getByRole("dialog", { name: "Navigation" })).toBeTruthy();
  await user.keyboard("{Escape}");
  await waitFor(() => expect(document.activeElement).toBe(navigation));

  await user.click(navigation);
  await user.click(screen.getByRole("button", { name: "Trash" }));
  expect(await screen.findByRole("heading", { name: "Trash" })).toBeTruthy();
  expect(screen.queryByRole("dialog", { name: "Navigation" })).toBeNull();
  await user.click(screen.getByRole("button", { name: "Open navigation" }));
  await user.click(screen.getByRole("button", { name: "Settings" }));
  expect(
    await screen.findByRole("button", { name: /, Settings sections/ }),
  ).toBeTruthy();
  expect(screen.queryByRole("dialog", { name: "Navigation" })).toBeNull();
});

test("Settings reads fresh data on every visit, checks the CLI at startup and again once opened, and moves focus in and out", async () => {
  hideSetupChecklist();
  vi.useFakeTimers();
  let tickets = 1;
  const calls: string[] = [];
  bridge.invoke.mockImplementation(
    async (command: string, args?: { id?: string }) => {
      calls.push(command);
      if (command === "list_projects" || command === "list_plans") return [];
      if (command === "find_tickets") return [];
      if (command === "workspace_info")
        return {
          path: "/data/ticketd.sqlite3",
          tickets,
          documents: 0,
          projects: 0,
          active_plans: 0,
          size_bytes: 4096,
          format_version: 20,
        };
      if (command === "check_cli") throw new Error("not installed");
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  // Read at startup for the Settings nav dot, so it is there on first paint.
  const cliChecks = () => calls.filter((call) => call === "check_cli").length;
  expect(cliChecks()).toBe(1);
  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(cliChecks()).toBeGreaterThan(1);
  expect(document.activeElement).toBe(
    screen.getByRole("heading", { level: 1, name: "Appearance" }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Backups & export" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(
    screen
      .getByRole("region", { name: "Location" })
      .querySelector(".settings-list-footer-text")?.textContent,
  ).toContain("1 ticket ");
  fireEvent.click(screen.getByRole("button", { name: /Back to All tickets/ }));
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Settings" }),
  );
  // LIVE2-12: the row under the resting pointer shows no hover fill until it moves.
  expect(document.documentElement.dataset.hoverHeld).toBe("");
  fireEvent.pointerMove(document.body);
  expect(document.documentElement.dataset.hoverHeld).toBeUndefined();
  tickets = 7;
  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  fireEvent.click(screen.getByRole("button", { name: "Backups & export" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(
    screen
      .getByRole("region", { name: "Location" })
      .querySelector(".settings-list-footer-text")?.textContent,
  ).toContain("7 tickets");
});

test("the update prompt card stays hidden while About shows the update itself, and coexists with transient StatusLine toasts", async () => {
  bridge.invoke.mockImplementation(
    async (command: string, args?: { id?: string }) => {
      if (command === "list_projects" || command === "list_plans") return [];
      if (command === "find_tickets") return [];
      if (
        command.startsWith("plugin:window|") ||
        command.startsWith("plugin:webview|")
      )
        return null;
      if (command === "check_cli") throw new Error("not installed");
      return bridgeDefault(command, args);
    },
  );
  // The updater only exists in the packaged app; this is a fake one.
  const platformStub = vi
    .spyOn(navigator, "platform", "get")
    .mockReturnValue("Win32");
  const uninstall = installNativeZoomBridge();
  const listen = vi.spyOn(updateClient, "listen").mockResolvedValue(() => {});
  const state = vi.spyOn(updateClient, "state").mockResolvedValue({
    revision: 1,
    automatic: true,
    dismissed: false,
    install_on_quit: false,
    status: "ready",
    update: {
      version: "0.3.0",
      release_url: "https://github.com/vantoan19/ticketd/releases/tag/v0.3.0",
      upgrades_workspace: true,
    },
  });
  try {
    render(<App />);
    const prompt = () => screen.queryByRole("region", { name: "Update ready" });
    const card = await screen.findByRole("region", { name: "Update ready" });
    expect(within(card).getByText("v0.3.0")).toBeTruthy();
    expect(
      within(card).getByRole("button", { name: "What’s new" }),
    ).toBeTruthy();
    expect(within(card).getByRole("button", { name: "Restart" })).toBeTruthy();
    expect(within(card).getByRole("button", { name: "Dismiss" })).toBeTruthy();

    // Trigger a transient StatusLine while the FloatingPromptCard is open: both stay visible.
    fireEvent.keyDown(document.body, { key: "=", ctrlKey: true });
    const zoomText = await screen.findByText("Zoom 110%");
    const statusLine = zoomText.closest('[role="status"]');
    expect(statusLine).toBeTruthy();
    expect(prompt()).toBeTruthy();
    expect(statusLine?.contains(prompt())).toBe(false);

    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    fireEvent.click(await screen.findByRole("button", { name: "About" }));
    await screen.findByRole("heading", { level: 1, name: "ticketd" });
    expect(screen.getAllByText("ticketd 0.3.0 is ready")).toHaveLength(1);
    expect(prompt()).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Appearance" }));
    await waitFor(() => expect(prompt()).toBeTruthy());

    // While nothing can be saved, the card waits.
    act(() => reportWorkspaceFailure("disk_full", "No space left on device"));
    await waitFor(() => expect(prompt()).toBeNull());
    act(() => clearWorkspaceFailure());
    await waitFor(() => expect(prompt()).toBeTruthy());
  } finally {
    listen.mockRestore();
    state.mockRestore();
    uninstall();
    platformStub.mockRestore();
  }
});

test("opens on Today by default for an existing Workspace and keeps the queue shortcuts", async () => {
  bridge.invoke.mockImplementation((command, args) => {
    if (command === "workspace_info")
      return { ...(bridgeDefault(command, args) as object), tickets: 1 };
    if (command === "today_planning_settings")
      return {
        helper: null,
        fallback_app: null,
        weekday: false,
        weekday_minute: 480,
        hidden: false,
      };
    if (command === "sidebar_counts")
      return {
        unread_inbox: 0,
        total: 10,
        ready: 4,
        in_progress: 2,
        runs_needing_you: 0,
      };
    return bridgeDefault(command, args);
  });
  render(<App />);
  expect(await screen.findByRole("tab", { name: "Today" })).toBeTruthy();
  const sidebar = within(
    screen.getByRole("navigation", { name: "Workspace views" }),
  );
  expect(sidebar.getAllByRole("button")[0]).toBe(
    sidebar.getByRole("button", { name: "Today" }),
  );
  expect(sidebar.queryByRole("button", { name: /^Ready/ })).toBeNull();
  fireEvent.keyDown(window, { key: "g" });
  fireEvent.keyDown(window, { key: "r" });
  expect(
    await screen.findByRole("heading", { name: /^All tickets/ }),
  ).toBeTruthy();
  expect(
    screen
      .getByRole("button", { name: "Filter by Ready, 4 tickets" })
      .getAttribute("aria-pressed"),
  ).toBe("true");
  fireEvent.click(
    screen.getByRole("button", { name: "Filter by In progress, 2 tickets" }),
  );
  expect(
    screen
      .getByRole("button", { name: "Filter by In progress, 2 tickets" })
      .getAttribute("aria-pressed"),
  ).toBe("true");
  fireEvent.keyDown(window, { key: "g" });
  fireEvent.keyDown(window, { key: "t" });
  expect(await screen.findByRole("tab", { name: "Today" })).toBeTruthy();
  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  const palette = await screen.findByRole("combobox", {
    name: "Search tickets and destinations",
  });
  fireEvent.change(palette, { target: { value: "Go to In progress" } });
  fireEvent.click(await screen.findByRole("option", { name: "In progress" }));
  expect(
    await screen.findByRole("heading", { name: /^All tickets/ }),
  ).toBeTruthy();
  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  fireEvent.change(
    await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    }),
    { target: { value: "Go to Today" } },
  );
  fireEvent.click(await screen.findByRole("option", { name: "Today" }));
  expect(await screen.findByRole("tab", { name: "Today" })).toBeTruthy();
});

test("Open Chat on a Today planning reply opens the planning transcript", async () => {
  const chatId = "planning-chat";
  const at = "2026-12-26T10:00:00Z";
  const reply =
    "The paper order comes first. Ask the shop about rush delivery.";
  const settings: PlanningSettings = {
    helper: { kind: "app", id: "codex" },
    fallback_app: "codex",
    weekday: false,
    weekday_minute: 480,
    hidden: false,
    start_on_today: true,
  };
  bridge.invoke.mockImplementation((command, args) => {
    if (command === "workspace_info")
      return { ...(bridgeDefault(command, args) as object), tickets: 1 };
    if (command === "show_ticket" && args?.reference === chatId) return null;
    if (command === "today_planning_settings") return settings;
    if (command === "today_planning")
      return {
        settings,
        turn: {
          id: "plan",
          chat_id: chatId,
          state: "finished",
          started_at: Date.parse(at) / 1000,
          question: null,
          suggested: false,
          message: "Help me plan for the fair",
        },
        suggestions: [],
        has_pending_suggestions: false,
        step: null,
        resets_at: null,
        conversation: {
          reply: "The paper order comes first.",
          options: [],
          next_step: null,
          changes: [],
          actions: [],
          can_undo: false,
        },
      };
    return bridgeDefault(command, args);
  });
  const chats = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: chatId,
          title: "Plan for Saturday",
          harness: { id: "codex", name: "Codex" },
        }),
        items: [
          { id: "reply", at, kind: "response", text: reply, state: "complete" },
        ],
      },
    ],
  });
  render(
    <ChatClientContext value={chats}>
      <App />
    </ChatClientContext>,
  );
  const planning = await screen.findByRole("region", {
    name: "Planning conversation",
  });
  fireEvent.click(within(planning).getByRole("button", { name: "Open Chat" }));
  const transcript = await screen.findByRole("region", {
    name: "Plan for Saturday",
  });
  expect(await within(transcript).findByText(reply)).toBeTruthy();
  expect(bridge.invoke).not.toHaveBeenCalledWith("show_ticket", {
    reference: chatId,
  });
});

test("Today explains the queue move once and dismissing the hint survives reopening", async () => {
  let hintDay = "2026-12-29";
  bridge.invoke.mockImplementation((command, args) => {
    if (command === "workspace_info")
      return { ...(bridgeDefault(command, args) as object), tickets: 1 };
    if (command === "today_planning_settings") {
      if (args?.dismissHint) hintDay = "";
      return {
        helper: null,
        fallback_app: null,
        weekday: false,
        weekday_minute: 480,
        hidden: false,
        migration_hint_day: hintDay,
      };
    }
    return bridgeDefault(command, args);
  });
  const first = render(<App />);
  const hint = await screen.findByRole("complementary", {
    name: "Ticket filters moved",
  });
  expect(hint.textContent).toContain(
    "Ready and In progress are now filters in All tickets.",
  );
  fireEvent.click(
    within(hint).getByRole("button", { name: "Dismiss ticket filters hint" }),
  );
  await waitFor(() =>
    expect(
      screen.queryByRole("complementary", { name: "Ticket filters moved" }),
    ).toBeNull(),
  );
  first.unmount();
  render(<App />);
  await screen.findByRole("tab", { name: "Today" });
  expect(
    screen.queryByRole("complementary", { name: "Ticket filters moved" }),
  ).toBeNull();
});

test("Today Settings saves the launch page, helper and scheduled suggestions", async () => {
  let settings: PlanningSettings = {
    helper: null,
    fallback_app: null,
    weekday: false,
    weekday_minute: 480,
    hidden: false,
    start_on_today: true,
  };
  bridge.invoke.mockImplementation((command, args) => {
    if (command === "workspace_info")
      return { ...(bridgeDefault(command, args) as object), tickets: 1 };
    if (command === "today_planning_settings") {
      const saved = args?.settings as PlanningSettings | undefined;
      if (saved) settings = saved;
      return settings;
    }
    if (command === "find_tickets") return [bulkTicket(1)];
    return bridgeDefault(command, args);
  });
  const chat = createMockChatClient({ chats: [] });
  chat.setHarnesses([
    { id: "codex", name: "Codex", status: "ready" },
    { id: "antigravity", name: "Antigravity", status: "ready" },
  ]);
  const first = render(
    <ChatClientContext value={chat}>
      <App />
    </ChatClientContext>,
  );
  await screen.findByRole("tab", { name: "Today" });
  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  const nav = await screen.findByRole("navigation", {
    name: "Settings sections",
  });
  fireEvent.click(within(nav).getByRole("button", { name: "Today" }));
  const opens = await screen.findByRole("combobox", {
    name: "Open ticketd on",
  });
  await waitFor(() => expect(opens.hasAttribute("disabled")).toBe(false));
  fireEvent.keyDown(opens, { key: "ArrowDown" });
  fireEvent.click(await screen.findByRole("option", { name: "All tickets" }));
  await waitFor(() => expect(settings.start_on_today).toBe(false));
  const offer = screen.getByRole("switch", {
    name: "Offer suggestions on Today",
  });
  await waitFor(() => expect(offer.hasAttribute("disabled")).toBe(false));
  fireEvent.click(offer);
  await waitFor(() => expect(settings.hidden).toBe(true));
  const helper = screen.getByRole("combobox", { name: "Who helps you plan" });
  const weekday = screen.getByRole("switch", {
    name: "Suggest to-dos every weekday",
  });
  await waitFor(() => expect(weekday.hasAttribute("disabled")).toBe(false));
  fireEvent.click(weekday);
  await waitFor(() => expect(settings.weekday).toBe(true));
  expect(settings.helper).toEqual({ kind: "app", id: "codex" });
  await waitFor(() => expect(helper.hasAttribute("disabled")).toBe(false));
  fireEvent.keyDown(helper, { key: "ArrowDown" });
  fireEvent.click(await screen.findByRole("option", { name: "Antigravity" }));
  await waitFor(() =>
    expect(settings.helper).toEqual({ kind: "app", id: "antigravity" }),
  );
  expect(settings.weekday).toBe(false);
  expect(weekday.hasAttribute("disabled")).toBe(true);
  first.unmount();
  render(<App />);
  await screen.findByRole("heading", { name: "All tickets" });
  expect(screen.queryByRole("tab", { name: "Today" })).toBeNull();
});
