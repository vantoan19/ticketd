// @vitest-environment jsdom
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { useCallback, useMemo, useState, type ComponentProps } from "react";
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
import { useSidebarLists } from "@/components/layout/use-sidebar-lists";
import { SidebarProvider } from "@/components/ui/sidebar";
import userEvent from "@testing-library/user-event";
import { agentsClient, type Agent } from "@/features/agents/client";
import type { AgentRoute } from "@/features/agents/route";
import type { Project } from "@/lib/api/client";
import { plansClient } from "@/lib/api/plans";
import { readWorkspaceId } from "@/lib/api/workspace-id";
import { useWorkspaceScope } from "@/lib/workspace-change";
import {
  rememberOpened,
  setPreference,
  setSidebarPin,
} from "@/lib/preferences";
import {
  fakeChangeSignal,
  type FakeChangeSignal,
} from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { deferred } from "@/lib/workspace-reads/test-support";
import { read, skip, useRead, useReplaced } from "@/lib/workspace-reads";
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
vi.mock("@/lib/api/workspace-id", () => ({
  readWorkspaceId: vi.fn(async () => "workspace"),
}));
vi.mock("@/features/agents/client", () => ({
  agentsClient: {
    list: vi.fn(async () => []),
    chats: vi.fn(async () => []),
  },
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
  vi.mocked(agentsClient.list).mockReset();
  vi.mocked(readWorkspaceId).mockReset();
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
  agentRoute?: AgentRoute;
  onOpenAgents?: (route: AgentRoute) => void;
  projectless?: boolean;
  loadProjects?: () => Promise<Project[]>;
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
  const staticRead = { known: true, failure: null, retry: async () => {} };
  const fetchedProjects = read({
    key: "sidebar-test-projects",
    call: over.loadProjects ?? (async () => []),
    failure: "list Projects",
  });
  const counts = {
    unread_inbox: 0,
    ready: 0,
    in_progress: 0,
    has_projectless_tickets: over.projectless ?? false,
  };
  function DirectorySidebar() {
    const currentScope = useWorkspaceScope();
    const [replacingScope, setReplacingScope] = useState<symbol>();
    const lists = useSidebarLists(replacingScope === currentScope);
    const [activePlan, setActivePlan] = useState(navigation.plan);
    const planNavigation = useMemo(
      () => ({ ...navigation, plan: activePlan }),
      [activePlan],
    );
    const chooseScope = useCallback<
      ComponentProps<typeof WorkspaceSidebar>["scope"]
    >((kind, project, plan) => {
      scope(kind, project, plan);
      if (typeof plan === "string") setActivePlan(plan);
    }, []);
    const replaceWorkspace = useReplaced();
    const fetched = useRead(fetchedProjects, over.loadProjects ? null : skip);
    return (
      <>
        {over.loadProjects && (
          <button
            type="button"
            onClick={() => {
              setReplacingScope(currentScope);
              void replaceWorkspace();
            }}
          >
            Replace Workspace
          </button>
        )}
        <WorkspaceSidebar
          view={over.agentRoute ? "agents" : "tickets"}
          agentRoute={over.agentRoute ?? null}
          onOpenAgents={over.onOpenAgents}
          onOpenPalette={onOpenPalette}
          createDisabledReason={null}
          counts={counts}
          setView={setView}
          projects={over.loadProjects ? (fetched.value ?? []) : projects}
          plans={plans}
          lists={lists}
          projectRead={
            over.loadProjects
              ? {
                  known: fetched.value !== undefined,
                  retry: fetched.retry,
                  failure: fetched.failure,
                }
              : staticRead
          }
          planRead={staticRead}
          scope={chooseScope}
          setCreating={setCreating}
          createTriggerRef={createTriggerRef}
          navigation={planNavigation}
          onError={onError}
          onProjectChange={onProjectChange}
        />
      </>
    );
  }
  const renderUi = () => (
    <TestReads {...(over.signal && { signal: over.signal })}>
      <StatusLineRegion>
        <SidebarProvider>
          <ChatFeatureContext value={feature as never}>
            <InboxAttentionContext value={attention}>
              <DirectorySidebar />
            </InboxAttentionContext>
          </ChatFeatureContext>
        </SidebarProvider>
      </StatusLineRegion>
    </TestReads>
  );
  return { ...render(renderUi()), renderUi, scope };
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

test("a selected Plan takes precedence over the retained Project scope", async () => {
  const { container } = mount({
    activeProject: "project",
    activePlan: "plan",
    projects: [{ id: "project", name: "Studio", paths: [] }],
    plans: [{ id: "plan", name: "Launch", archived: false }],
  });
  const plan = await screen.findByRole("button", { name: "Launch" });
  expect(
    Array.from(container.querySelectorAll('[aria-current="page"]')),
  ).toEqual([plan]);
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

test("Plans keep the recent and active rows and move focus to the next Plan when revealing hidden work", async () => {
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
    name: /Show 1 more.*1 with work to review/,
  });
  expect(
    group
      .getAllByRole("button")
      .filter(
        (button) =>
          button.hasAttribute("aria-describedby") ||
          button.getAttribute("aria-label")?.startsWith("Plan "),
      )
      .map((button) => button.getAttribute("aria-label")),
  ).toEqual(["Plan 6", "Plan 1", "Plan 2", "Plan 3", "Plan 4", "Plan 7"]);
  fireEvent.click(more);
  expect(
    group.getByRole("button", {
      name: "Plan 5",
      description: "2 in review · 1/3 completed",
    }),
  ).toBeTruthy();
  expect(document.activeElement).toBe(
    group.getByRole("button", { name: "Plan 5" }),
  );
  expect(group.queryByText("Plan 0")).toBeNull();
  expect(
    group.queryByRole("button", { name: /Show .* more|Show fewer/ }),
  ).toBeNull();
  const order = () =>
    group
      .getAllByRole("button")
      .filter((button) => button.dataset.slot === "sidebar-menu-button");
  const revealed = order();
  fireEvent.click(group.getByRole("button", { name: "Plan 5" }));
  expect(
    group.getByRole("button", { name: "Plan 5", current: "page" }),
  ).toBeTruthy();
  expect(order()).toEqual(revealed);
});

test("a Plan's draft and the five Plan rows survive resizing below 1000 pixels", async () => {
  vi.stubGlobal("innerHeight", 1000);
  const plans = Array.from({ length: 7 }, (_, index) => ({
    id: `p${index}`,
    name: `Plan ${index}`,
    archived: false,
  }));
  mount({ plans });
  const row = await screen.findByRole("button", { name: "Plan 4" });
  row.focus();
  fireEvent.keyDown(row, { key: "F10", shiftKey: true });
  fireEvent.click(screen.getByRole("menuitem", { name: "Rename" }));
  const input = await screen.findByLabelText("Plan name");
  fireEvent.change(input, { target: { value: "Still editing" } });

  vi.stubGlobal("innerHeight", 999);
  fireEvent.resize(window);
  expect(screen.getByText("Show 2 more")).toBeTruthy();
  expect(screen.getByDisplayValue("Still editing")).toBe(input);
  vi.stubGlobal("innerHeight", 1000);
  fireEvent.resize(window);
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(document.activeElement).toBe(row));
});

test("Show more keeps a narrow window's navigation open", async () => {
  mount({
    projects: ["Shop", "Studio", "Press", "Office", "Home", "Lab"].map(
      (name) => ({
        id: name,
        name,
        paths: [],
      }),
    ),
  });
  const more = await screen.findByRole("button", { name: /^Show \d+ more$/ });
  expect(more.getAttribute("data-sidebar-dismiss")).toBe("false");
});

test("Project pins reorder records locally, keep duplicate names distinct and exclude No project from the quota", async () => {
  const name = "Long " + "Project ".repeat(17) + "name";
  const { scope } = mount({
    projects: ["Twin", "Twin", name, "Studio", "Office", "Lab"].map(
      (name, index) => ({
        id: `project-${index}`,
        name,
        paths: [],
      }),
    ),
    projectless: true,
  });
  const group = within(
    screen.getByRole("navigation", { name: "Project scopes" }),
  );
  const pin = await group.findByRole("button", { name: `Pin ${name}` });
  rememberOpened("project-4");
  fireEvent.click(pin);
  expect(
    group
      .getByRole("button", { name: `Unpin ${name}` })
      .getAttribute("aria-pressed"),
  ).toBe("true");
  expect(group.getAllByRole("button", { name: "Twin" })).toHaveLength(2);
  expect(group.getByRole("button", { name: "No project" })).toBeTruthy();
  expect(group.queryByRole("button", { name: "Pin No project" })).toBeNull();
  expect(group.queryByRole("button", { name: "Show 1 more" })).toBeNull();
  expect(
    group
      .getAllByRole("button")
      .filter((button) => button.dataset.slot === "sidebar-menu-button")
      .map((button) => button.textContent?.trim()),
  ).toEqual([name, "Twin", "Twin", "Studio", "Office", "Lab", "No project"]);
  expect(scope).not.toHaveBeenCalled();
});

test("Personal Agents show two pins, five recents, the ninth unpinned selection and exactly four more", async () => {
  const agents = Array.from({ length: 12 }, (_, index): Agent => ({
    id: `agent-${index + 1}`,
    name: `Agent ${index + 1}`,
    handle: `agent${index + 1}`,
    avatar: "",
    handle_ambiguous: false,
    description: "",
    instructions: "",
    preferences: "",
    runs_with: { harness: "codex", model: null },
    advisers: [],
  }));
  vi.mocked(agentsClient.list).mockResolvedValue(agents);
  setSidebarPin("workspace", "agents", "agent-12", true);
  setSidebarPin("workspace", "agents", "agent-11", true);
  const onOpenAgents = vi.fn();
  mount({ agentRoute: { page: "home", agentId: "agent-9" }, onOpenAgents });
  const more = await screen.findByRole("button", { name: "Show 4 more" });
  const group = within(
    screen.getByRole("navigation", { name: "Personal Agents" }),
  );
  expect(
    group.getByRole("button", { name: /^Agent 9 /, current: "page" }),
  ).toBeTruthy();
  const user = userEvent.setup();
  more.focus();
  await user.keyboard("{Enter}");
  expect(document.activeElement).toBe(
    group.getByRole("button", { name: /^Agent 6 / }),
  );
  const pin = group.getByRole("button", { name: "Pin Agent 6" });
  pin.focus();
  await user.keyboard(" ");
  expect(document.activeElement).toBe(
    group.getByRole("button", { name: "Unpin Agent 6" }),
  );
  expect(onOpenAgents).not.toHaveBeenCalled();
  expect(group.queryByRole("button", { name: /Show/ })).toBeNull();
});

test("Workspace replacement hides old rows even when the change token is delayed and fails", async () => {
  const token = deferred<void>();
  const owner = deferred<string>();
  const next = deferred<Project[]>();
  const oldProjects = Array.from({ length: 7 }, (_, i): Project => ({
    id: `p${i}`,
    name: `Old Project ${i}`,
    path: "",
    paths: [],
  }));
  const newProjects = oldProjects.map((project, i) => ({
    ...project,
    name: `New Project ${i}`,
  }));
  const loadProjects = vi
    .fn<() => Promise<Project[]>>()
    .mockResolvedValueOnce(oldProjects)
    .mockReturnValue(next.promise);
  vi.mocked(readWorkspaceId)
    .mockResolvedValueOnce("workspace")
    .mockReturnValueOnce(owner.promise);
  setSidebarPin("workspace", "projects", "p5", true);
  setSidebarPin("other", "projects", "p2", true);
  mount({ loadProjects, signal: fakeChangeSignal(() => token.promise) });
  const group = within(
    screen.getByRole("navigation", { name: "Project scopes" }),
  );
  await group.findByRole("button", { name: "Unpin Old Project 5" });
  fireEvent.click(group.getByRole("button", { name: "Unpin Old Project 5" }));
  fireEvent.click(group.getByRole("button", { name: "Show 2 more" }));
  expect(group.getByRole("button", { name: "Old Project 6" })).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Replace Workspace" }));
  expect(group.queryAllByRole("button", { name: /Old Project/ })).toHaveLength(
    0,
  );
  expect(loadProjects).toHaveBeenCalledTimes(1);
  await act(async () => token.reject(new Error("Change token read failed")));
  await waitFor(() => expect(loadProjects).toHaveBeenCalledTimes(2));
  expect(group.queryByRole("button", { name: /Old Project/ })).toBeNull();
  await act(async () => next.resolve(newProjects));
  expect(group.queryByRole("button", { name: /New Project/ })).toBeNull();
  await act(async () => owner.resolve("other"));
  expect(
    group.getByRole("button", { name: "Unpin New Project 2" }),
  ).toBeTruthy();
  expect(group.queryByRole("button", { name: "New Project 6" })).toBeNull();
});

test("a failed Project read offers Retry while its directory and other groups stay available", async () => {
  const loadProjects = vi
    .fn<() => Promise<Project[]>>()
    .mockRejectedValueOnce({
      code: "workspace_locked",
      message: "Database locked",
    })
    .mockResolvedValue([]);
  const setView = vi.fn();
  mount({ loadProjects, setView });
  const group = within(
    screen.getByRole("navigation", { name: "Project scopes" }),
  );
  expect(group.getByText("Loading Project scopes")).toBeTruthy();
  const retry = await group.findByRole("button", { name: "Retry" });
  expect(group.queryByText("No projects yet")).toBeNull();
  expect(screen.getByText("No plans yet")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Projects" }));
  expect(setView).toHaveBeenCalledWith("projects");
  fireEvent.click(retry);
  expect(await group.findByText("No projects yet")).toBeTruthy();
});

test("the collapsed Projects menu shows loading and stays open when Retry reloads the list", async () => {
  setPreference("sidebar", "folded");
  const pending = deferred<Project[]>();
  const loadProjects = vi
    .fn<() => Promise<Project[]>>()
    .mockReturnValueOnce(pending.promise)
    .mockResolvedValue([
      { id: "new-project", name: "Studio", path: "", paths: [] },
    ]);
  mount({ loadProjects });
  const user = userEvent.setup();
  screen.getByRole("button", { name: "Projects" }).focus();
  await user.keyboard("{Enter}");
  const menu = within(await screen.findByRole("menu"));
  expect(menu.getByText("Loading Projects")).toBeTruthy();
  expect(menu.getByRole("menuitem", { name: "All projects" })).toBeTruthy();
  await act(async () =>
    pending.reject({ code: "workspace_locked", message: "Database locked" }),
  );
  const retry = await menu.findByRole("menuitem", { name: "Retry" });
  retry.focus();
  await user.keyboard("{Enter}");
  expect(
    await menu.findByRole("menuitemradio", { name: "Studio" }),
  ).toBeTruthy();
  expect(document.activeElement).toBe(
    menu.getByRole("menuitem", { name: "All projects" }),
  );
});

test("the collapsed Plans menu can retry the failed Workspace ID without losing its directory action", async () => {
  setPreference("sidebar", "folded");
  vi.mocked(readWorkspaceId).mockRejectedValueOnce({
    code: "workspace_locked",
    message: "Database locked",
  });
  mount({ plans: [{ id: "p1", name: "Launch", archived: false }] });
  const user = userEvent.setup();
  screen.getByRole("button", { name: "Plans" }).focus();
  await user.keyboard("{Enter}");
  const menu = within(await screen.findByRole("menu"));
  expect(await menu.findByText(/load sidebar pins/)).toBeTruthy();
  expect(menu.getByRole("menuitem", { name: "All Plans" })).toBeTruthy();
  fireEvent.click(menu.getByRole("menuitem", { name: "Retry" }));
  expect(
    await menu.findByRole("menuitemradio", { name: "Launch" }),
  ).toBeTruthy();
});
