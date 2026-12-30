// @vitest-environment jsdom
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { preloadAllLazyViews } from "@/app/lazy-view";
import { WorkspaceSidebar } from "@/components/layout/WorkspaceSidebar";
import { SidebarProvider } from "@/components/ui/sidebar";
import { plansClient } from "@/lib/api/plans";
import { setPreference } from "@/lib/preferences";
import {
  fakeChangeSignal,
  type FakeChangeSignal,
} from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { StatusLineRegion } from "@/components/ui/status-line";
import {
  ChatFeatureContext,
  NO_CHAT_OVERVIEW,
} from "@/features/chats/use-chats";
import { InboxAttentionContext } from "@/features/tickets/use-inbox-attention";
import type { Attention } from "@/features/tickets/use-inbox-attention";

const setRead = vi.hoisted(() => vi.fn(async () => {}));
vi.mock("@/lib/api/inbox", () => ({ inboxClient: { setRead } }));
vi.mock("@/lib/api/plans", () => ({
  plansClient: { activeCounts: vi.fn(async () => ({})) },
}));

beforeAll(async () => {
  await preloadAllLazyViews();
});

// It is drawn whenever the sidebar itself is, so it counts those draws.
const drawn = vi.hoisted(() => vi.fn(() => null));
vi.mock("@/features/sync-status/SidebarSyncStatus", () => ({
  SidebarSyncStatus: drawn,
}));
vi.mock("@/components/layout/SidebarSettingsButton", () => ({
  SidebarSettingsButton: () => null,
}));

afterEach(() => {
  cleanup();
  vi.mocked(plansClient.activeCounts).mockReset();
  localStorage.clear();
  vi.unstubAllGlobals();
});

function mount(over: {
  setView?: (view: string) => void;
  setCreating?: (value: boolean) => void;
  requestChat?: (request: unknown) => void;
  unread?: number;
  needsCount?: number;
  reload?: () => void;
  plans?: { id: string; name: string; archived: boolean }[];
  activePlan?: string;
  signal?: FakeChangeSignal;
  projects?: { id: string; name: string; paths: string[] }[];
  activeProject?: string;
}) {
  const attention = {
    entries: Array.from({ length: over.unread ?? 0 }, (_, id) => ({
      id: id + 1,
      read: false,
    })),
    needsCount: over.needsCount ?? 0,
    reload: over.reload ?? vi.fn(),
  } as unknown as Attention;
  const feature = {
    overview: NO_CHAT_OVERVIEW,
    requestChat: over.requestChat ?? vi.fn(),
  };
  const setView = (over.setView ?? vi.fn()) as never;
  const setCreating = over.setCreating ?? vi.fn();
  const onOpenPalette = vi.fn();
  const scope = vi.fn();
  const onError = vi.fn();
  const onProjectChange = async () => {};
  const createTriggerRef = { current: null };
  const navigation = {
    kind: "all" as const,
    project: over.activeProject ?? "all",
    plan: over.activePlan ?? "",
  };
  const projects = (over.projects ?? []) as never;
  const plans = over.plans ?? [];
  const renderUi = () => (
    <TestReads {...(over.signal && { signal: over.signal })}>
      <StatusLineRegion>
        <SidebarProvider>
          <ChatFeatureContext value={feature as never}>
            <InboxAttentionContext value={attention}>
              <WorkspaceSidebar
                view="tickets"
                onOpenPalette={onOpenPalette}
                createDisabledReason={null}
                counts={null}
                setView={setView}
                projects={projects}
                plans={plans}
                scope={scope}
                setCreating={setCreating}
                createTriggerRef={createTriggerRef}
                navigation={navigation}
                onError={onError}
                onProjectChange={onProjectChange}
              />
            </InboxAttentionContext>
          </ChatFeatureContext>
        </SidebarProvider>
      </StatusLineRegion>
    </TestReads>
  );
  return { ...render(renderUi()), renderUi };
}

test("All tickets offers Open and New ticket", () => {
  const setCreating = vi.fn();
  mount({ setCreating });
  fireEvent.contextMenu(screen.getByRole("button", { name: /All tickets/ }));
  expect(
    screen.getByRole("menu", { name: "All tickets actions" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("menuitem", { name: "New ticket" }));
  expect(setCreating).toHaveBeenCalledWith(true);
});

test("Chats offers New Chat and Inbox marks everything read with Undo", async () => {
  const requestChat = vi.fn();
  mount({ requestChat, unread: 2 });
  fireEvent.contextMenu(screen.getByRole("button", { name: /^Chats/ }));
  fireEvent.click(screen.getByRole("menuitem", { name: "New Chat" }));
  expect(requestChat).toHaveBeenCalledWith({ kind: "new" });
  fireEvent.contextMenu(screen.getByRole("button", { name: /^Inbox/ }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Mark all as read" }));
  await waitFor(() => expect(setRead).toHaveBeenCalled());
  expect((setRead.mock.calls[0] as unknown[])[0]).toEqual([1, 2]);
  expect((setRead.mock.calls[0] as unknown[])[1]).toBe(true);
});

test.each(["open", "folded"] as const)(
  "Inbox announces attention and offers keyboard read actions when the sidebar is %s",
  (sidebar) => {
    setPreference("sidebar", sidebar);
    mount({ unread: 2, needsCount: 2 });
    const inbox = screen.getByRole("button", { name: "Inbox, 2 need you" });
    inbox.focus();
    fireEvent.keyDown(inbox, { key: "F10", shiftKey: true });
    const menu = screen.getByRole("menu", { name: "Inbox actions" });
    expect(
      within(menu)
        .getByRole("menuitem", { name: "Mark all as read" })
        .getAttribute("aria-disabled"),
    ).not.toBe("true");
  },
);

test("Inbox's Mark all as read is unavailable with nothing unread", () => {
  mount({ unread: 0 });
  fireEvent.contextMenu(screen.getByRole("button", { name: /^Inbox/ }));
  expect(
    screen
      .getByRole("menuitem", { name: /Mark all as read/ })
      .getAttribute("aria-disabled"),
  ).toBe("true");
});

test("renders the Desktop 70 wordmark, search jump hint, and section hierarchy", () => {
  const { container } = mount({});
  const wordmark = container.querySelector(".sidebar-wordmark");
  expect(wordmark?.textContent).toBe("ticketd_");
  expect(screen.getByRole("button", { name: "Collapse sidebar" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "New ticket" })).toBeTruthy();
  const jump = screen.getByRole("button", { name: "Search or jump to…" });
  expect(jump.querySelector(".ui-button-key-hint")?.textContent).toBeTruthy();
  expect(screen.getByRole("button", { name: "Projects" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Plans" })).toBeTruthy();
  expect(screen.getByText("Context").className).toContain("sidebar-heading");
});

test("opens each primary and Context destination from its own row", () => {
  const setView = vi.fn();
  mount({ setView });
  const primary = within(
    screen.getByRole("navigation", { name: "Workspace views" }),
  );
  expect(
    primary.getAllByRole("button").map((row) => row.textContent?.trim()),
  ).toEqual([
    "Today",
    "Inbox",
    "All tickets",
    "Chats",
    "Whiteboard",
    "Automations",
  ]);
  const context = within(screen.getByRole("navigation", { name: "Context" }));
  expect(
    context.getAllByRole("button").map((row) => row.textContent?.trim()),
  ).toEqual(["Documents", "Artifacts", "Files"]);
  fireEvent.click(primary.getByRole("button", { name: "Whiteboard" }));
  fireEvent.click(context.getByRole("button", { name: "Files" }));
  expect(setView.mock.calls).toEqual([["whiteboards"], ["attachments"]]);
});

test("a selected Plan takes precedence over the retained Project scope", () => {
  const { container } = mount({
    activeProject: "project",
    activePlan: "plan",
    projects: [{ id: "project", name: "Studio", paths: [] }],
    plans: [{ id: "plan", name: "Launch", archived: false }],
  });
  expect(
    Array.from(container.querySelectorAll('[aria-current="page"]')),
  ).toEqual([screen.getByRole("button", { name: "Launch" })]);
});

test("stays still when its parent re-renders with unchanged props", () => {
  const { rerender, renderUi } = mount({});
  expect(drawn).toHaveBeenCalled();
  drawn.mockClear();
  rerender(renderUi());
  expect(drawn).not.toHaveBeenCalled();
});

test("a change that leaves its Plans unchanged does not draw it again, and a real change updates counts immediately", async () => {
  let done = 2;
  const activeCounts = vi.mocked(plansClient.activeCounts);
  activeCounts.mockImplementation(async () => ({
    p1: {
      todo: 1,
      in_progress: 0,
      in_review: 0,
      done,
      canceled: 0,
      duplicate: 0,
    },
  }));
  const signal = fakeChangeSignal();
  mount({ plans: [{ id: "p1", name: "Launch", archived: false }], signal });
  await screen.findByText("2/3");
  expect(drawn).toHaveBeenCalled();
  drawn.mockClear();
  activeCounts.mockClear();

  await act(async () => signal.change());
  expect(activeCounts).toHaveBeenCalledTimes(1);
  expect(activeCounts).toHaveBeenCalledWith(["p1"]);
  expect(drawn).not.toHaveBeenCalled();

  done = 3;
  await act(async () => signal.change());
  expect(await screen.findByText("3/4")).toBeTruthy();
});

test("folded Plans mount only the recent and active rows but include hidden reviews", async () => {
  const plans = Array.from({ length: 8 }, (_, index) => ({
    id: `p${index}`,
    name: `Plan ${index}`,
    archived: index === 0,
  }));
  setPreference("sidebarOpened", { p6: 1 });
  const review = {
    todo: 0,
    in_progress: 0,
    in_review: 2,
    done: 1,
    canceled: 0,
    duplicate: 0,
  };
  vi.mocked(plansClient.activeCounts).mockResolvedValue({
    p5: review,
    p7: review,
  });
  mount({ plans, activePlan: "p7" });
  const group = within(screen.getByRole("navigation", { name: "Plan scopes" }));
  const more = await group.findByRole("button", {
    name: /Show 3 more.*1 with work to review/,
  });
  expect(
    group
      .getAllByRole("button", { hidden: true })
      .filter((button) => button !== more)
      .map((button) => button.getAttribute("aria-label")),
  ).toEqual(["Plan 6", "Plan 1", "Plan 2", "Plan 7"]);
  fireEvent.click(more);
  expect(
    group.getByRole("button", {
      name: "Plan 5",
      description: "2 in review · 1/3 completed",
    }),
  ).toBeTruthy();
  expect(group.queryByText("Plan 0")).toBeNull();
  fireEvent.click(group.getByRole("button", { name: "Show fewer" }));
  expect(group.queryByRole("button", { name: "Plan 5" })).toBeNull();
  expect(group.getByRole("button", { name: "Plan 7" })).toBeTruthy();
});

test("a Plan's rename draft survives a resize that hides the row", async () => {
  vi.stubGlobal("innerHeight", 1000);
  const plans = Array.from({ length: 7 }, (_, index) => ({
    id: `p${index}`,
    name: `Plan ${index}`,
    archived: false,
  }));
  mount({ plans });
  const row = screen.getByRole("button", { name: "Plan 4" });
  row.focus();
  fireEvent.keyDown(row, { key: "F10", shiftKey: true });
  fireEvent.click(screen.getByRole("menuitem", { name: "Rename" }));
  const input = await screen.findByLabelText("Plan name");
  fireEvent.change(input, { target: { value: "Still editing" } });

  vi.stubGlobal("innerHeight", 999);
  fireEvent.resize(window);
  expect(screen.getByText("Show 4 more")).toBeTruthy();
  expect(screen.getByDisplayValue("Still editing")).toBe(input);
  vi.stubGlobal("innerHeight", 1000);
  fireEvent.resize(window);
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(document.activeElement).toBe(row));
});

test("Show more keeps a narrow window's navigation open", () => {
  mount({
    projects: ["Shop", "Studio", "Press", "Office", "Home"].map((name) => ({
      id: name,
      name,
      paths: [],
    })),
  });
  const more = screen.getByRole("button", { name: /^Show \d+ more$/ });
  expect(more.getAttribute("data-sidebar-dismiss")).toBe("false");
});
