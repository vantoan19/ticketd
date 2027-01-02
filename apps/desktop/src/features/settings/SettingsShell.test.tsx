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
import { useState } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RestorePointsProvider } from "@/features/backups/RestorePointsProvider";
import { SettingsView } from "@/features/settings/SettingsView";
import { SettingsNav } from "@/features/settings/SettingsNav";
import { SettingsStateProvider } from "@/features/settings/settings-state";
import type { SettingsPageId } from "@/features/settings/settings-sections";
import { cliClient, type CliStatus } from "@/lib/api/cli";
import { agentSkillsClient } from "@/lib/api/agent-skills";
import { sourcesClient } from "@/lib/api/sources";
import { workspaceClient } from "@/lib/api/workspace";
import { syncApi, type SyncStatus } from "@/lib/sync-api";
import { defaultQuickCaptureClient } from "@/features/quick-capture/client";
import { SyncStatusContext } from "@/features/sync/sync-status";
import {
  notConnected,
  syncSettings,
  syncStatus,
} from "@/features/sync/sync-fixtures";
import { githubSource } from "@/test/source-fixtures";
import { TestReads } from "@/lib/workspace-reads/testing";

const connected = {
  ...githubSource,
  saved: {
    id: "github",
    name: "GitHub",
    provider: "github",
    config: {},
    account: "octo",
    saved_at: "2026-01-01T00:00:00Z",
  },
};

const directory = vi.hoisted(() => ({ connectors: [] as unknown[] }));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (command: string) =>
    command === "workspace_instructions"
      ? { active_guide_id: null, guides: [], trashed_guide: null, topics: [] }
      : command === "list_plugin_connectors"
        ? directory.connectors
        : 104857600,
  ),
}));
vi.mock("@/lib/api/workspace", () => ({
  workspaceClient: {
    info: vi.fn(),
    reveal: vi.fn(),
    openLink: vi.fn(),
    restorePoints: vi.fn(),
    saveRestorePoint: vi.fn(),
    chooseSavePath: vi.fn(),
    chooseBackupFile: vi.fn(),
    inspectBackup: vi.fn(),
  },
}));
vi.mock("@/lib/api/cli", () => ({ cliClient: { check: vi.fn() } }));
vi.mock("@/lib/api/agent-skills", () => ({
  agentSkillsClient: { list: vi.fn(), install: vi.fn() },
}));
vi.mock("@/lib/api/notifications", () => ({
  notificationClient: {
    permission: vi.fn(async () => ({
      state: "allowed",
      reported: true,
      settings: true,
    })),
    notify: vi.fn(),
  },
}));
vi.mock("@/lib/api/client", () => ({
  client: { exportWorkspace: vi.fn() },
}));
vi.mock("@/lib/api/sources", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/api/sources")>()),
  sourcesClient: {
    list: vi.fn(),
    checkConnection: vi.fn(),
    configurationSummary: vi.fn(),
    repositoryRoutes: vi.fn().mockResolvedValue([]),
    options: vi.fn(),
    preview: vi.fn(),
    save: vi.fn(),
  },
}));
vi.mock("@/lib/sync-api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/sync-api")>()),
  syncApi: {
    status: vi.fn(),
    settings: vi.fn(),
    setSettings: vi.fn(),
    setupOptions: vi.fn(),
    devices: vi.fn(),
    flushOnExit: vi.fn(),
  },
}));

const installed: CliStatus = {
  found: true,
  on_path: true,
  path: "/usr/local/bin/ticketd",
  version: "0.1.0",
  version_matches: true,
  workspace_path: "/w",
  workspace_matches: true,
  app_version: "0.1.0",
  app_workspace_path: "/w",
  suggested_directory: "~/.local/bin",
};

beforeEach(() => {
  vi.mocked(cliClient.check).mockResolvedValue(installed);
  vi.mocked(agentSkillsClient.list).mockResolvedValue([]);
  vi.mocked(sourcesClient.list).mockResolvedValue([]);
  vi.mocked(workspaceClient.info).mockResolvedValue({
    path: "/w/workspace.sqlite3",
    tickets: 1,
    projects: 1,
    active_plans: 0,
    documents: 0,
    size_bytes: 10,
    format_version: 20,
  });
  vi.mocked(workspaceClient.restorePoints).mockResolvedValue({
    points: [],
    total_bytes: 0,
  });
  vi.mocked(syncApi.status).mockResolvedValue(notConnected());
  vi.mocked(syncApi.settings).mockResolvedValue(syncSettings());
  vi.mocked(syncApi.devices).mockResolvedValue([]);
});

afterEach(() => {
  cleanup();
  localStorage.clear();
  directory.connectors = [];
  vi.clearAllMocks();
  vi.restoreAllMocks();
});

/** Settings as the app mounts it: one state, a nav and the page it selects. */
function Settings({
  initial = "appearance",
  sync = null,
}: {
  initial?: SettingsPageId;
  sync?: SyncStatus | null;
}) {
  const [selected, setSelected] = useState<SettingsPageId>(initial);
  return (
    <TestReads>
      <SyncStatusContext.Provider
        value={{
          status: sync,
          apply: () => {},
          refresh: () => Promise.reject(new Error("unused")),
          openSettings: () => {},
          openReview: () => {},
        }}
      >
        <RestorePointsProvider>
          <SettingsStateProvider onOpenPage={setSelected}>
            <SettingsNav
              selected={selected}
              onSelect={setSelected}
              onBack={() => {}}
            />
            <SettingsView
              selected={selected}
              onSelect={setSelected}
              onRestore={async () => {}}
            />
          </SettingsStateProvider>
        </RestorePointsProvider>
      </SyncStatusContext.Provider>
    </TestReads>
  );
}

/** A nav entry by the start of its name; a dot adds its label to the name. */
const navItem = (name: string | RegExp) =>
  within(screen.getByRole("complementary", { name: "Settings" })).getByRole(
    "button",
    { name: typeof name === "string" ? new RegExp(`^${name}`) : name },
  );

test("the nav lists the decided groups and pages in order, with no entry per connection", async () => {
  vi.mocked(sourcesClient.list).mockResolvedValue([connected]);
  render(<Settings />);
  await act(async () => {});
  const nav = screen.getByRole("navigation", { name: "Settings sections" });
  const groups = within(nav)
    .getAllByRole("group")
    .map((group) => [
      group.getAttribute("aria-label"),
      Array.from(group.querySelectorAll("li button")).map(
        (button) => button.textContent,
      ),
    ]);
  expect(groups).toEqual([
    // Above the groups, with no heading, until it is finished or hidden.
    ["Setup", [expect.stringMatching(/^Set up ticketd \d of 5$/)]],
    [
      "Preferences",
      [
        "Appearance",
        "Today",
        "Attention",
        "Terminal",
        "Browser",
        "Quick capture",
      ],
    ],
    [
      "Workspace",
      [
        "Workspace sync",
        "Storage",
        "Backups & export",
        "Tags",
        "Ticket types",
        "Workflow",
        "Templates",
      ],
    ],
    [
      "AI",
      [
        "Command line",
        "Agent skills",
        "Chat apps",
        "Instructions",
        "Automations",
      ],
    ],
    ["Connections", ["Ticket sources", "Plugins", "Source Control"]],
    ["Help", ["Keyboard shortcuts", "Diagnostics", "About"]],
  ]);
  // The search field sits above the groups and is a field, not a row.
  expect(
    screen.getByRole("searchbox", { name: "Search settings" }),
  ).toBeTruthy();
  fireEvent.click(navItem("Chat apps"));
  expect(
    screen.getByRole("heading", { level: 1, name: "Chat apps" }),
  ).toBeTruthy();
  expect(navItem("Chat apps").getAttribute("aria-current")).toBe("page");
  expect(
    screen.getByRole("navigation", { name: "Breadcrumb" }).textContent,
  ).toBe("AIChat apps");
});

test("every page opens with its title and one job line, and no page says changes apply right away", async () => {
  render(<Settings />);
  await act(async () => {});
  const jobs: [string, string][] = [
    ["Appearance", "Choose a theme and how tickets open on this computer."],
    ["Today", "What ticketd opens on, and who helps you plan your day."],
    ["Attention", "What reaches your Inbox, and when ticketd notifies you."],
    [
      "Terminal",
      "Choose where a shell starts when the Chat, ticket or Plan has no folder on this computer.",
    ],
    [
      "Browser",
      "How links open, and what the Browser remembers on this computer.",
    ],
    [
      "Quick capture",
      "Create tickets and Documents from the menu bar or any app on this computer.",
    ],
    ["Storage", "Local worktrees, Chat folders and attachment storage."],
    [
      "Backups & export",
      "Where this Workspace lives, copies you can go back to, and how to take it with you.",
    ],
    [
      "Agent skills",
      "Teaches the agents on this computer to use ticketd without being told.",
    ],
    ["Instructions", "Tell agents how you work in this Workspace."],
    ["Ticket sources", "Bring issues from your other trackers in as tickets."],
    ["Plugins", "Let your agents use the services you work in."],
    [
      "Source Control",
      "Use your GitHub CLI login to see review and checks on linked pull requests.",
    ],
    ["Keyboard shortcuts", "Every keyboard shortcut in one list."],
  ];
  for (const [name, job] of jobs) {
    fireEvent.click(navItem(name));
    const heading = await screen.findByRole("heading", { level: 1, name });
    expect(heading.closest("header")?.querySelector("p")?.textContent).toBe(
      job,
    );
    expect(screen.queryByText("Changes apply right away")).toBeNull();
  }
});

test("Automations opens from Settings", async () => {
  render(<Settings />);
  await act(async () => {});
  fireEvent.click(navItem("Automations"));
  expect(
    screen.getByRole("heading", { level: 1, name: "Automations" }),
  ).toBeTruthy();
  expect(
    screen.getByRole("navigation", { name: "Breadcrumb" }).textContent,
  ).toBe("AIAutomations");
});

test("choosing a page opens only it and moves focus to its title", async () => {
  render(<Settings />);
  await act(async () => {});
  expect(
    screen.getByRole("heading", { level: 1, name: "Appearance" }),
  ).toBeTruthy();
  fireEvent.click(navItem("Backups & export"));
  const title = screen.getByRole("heading", {
    level: 1,
    name: "Backups & export",
  });
  expect(document.activeElement).toBe(title);
  expect(navItem("Backups & export").getAttribute("aria-current")).toBe("page");
  expect(navItem("Appearance").getAttribute("aria-current")).toBeNull();
  expect(screen.queryByRole("heading", { name: "Appearance" })).toBeNull();
  expect(
    screen.getByRole("navigation", { name: "Breadcrumb" }).textContent,
  ).toBe("WorkspaceBackups & export");
});

test("choosing Plugins again from an open connector returns to the directory", async () => {
  directory.connectors = [
    {
      id: "linear",
      name: "Linear",
      description: "Issues, projects, and comments.",
      host: "mcp.example.test",
      opens: "In the teams your API key opens.",
      reads: "",
      asks: "",
      sign_in: "browser_or_api_key",
      uses_browser: false,
      status: "connected",
      account: { name: "sample-user", details: "Sample team" },
    },
  ];
  render(<Settings initial="plugins" />);
  fireEvent.click(await screen.findByRole("button", { name: "Linear" }));
  await screen.findByRole("heading", { level: 1, name: "Linear" });
  fireEvent.click(navItem(/^Plugins$/));
  await screen.findByRole("heading", { level: 1, name: "Plugins" });
  expect(
    screen.queryByRole("heading", { level: 1, name: "Linear" }),
  ).toBeNull();
});

test("the old page names land on the page that replaced them", async () => {
  const landings: [SettingsPageId | string, string][] = [
    ["files", "Storage"],
    ["attachments", "Storage"],
    ["google-drive", "Storage"],
    ["location", "Backups & export"],
    ["backups", "Backups & export"],
    ["export", "Backups & export"],
    ["chat", "Chat apps"],
    ["sources", "Ticket sources"],
  ];
  for (const [old, page] of landings) {
    const { unmount } = render(<Settings initial={old as SettingsPageId} />);
    await act(async () => {});
    expect(screen.getByRole("heading", { level: 1, name: page })).toBeTruthy();
    expect(navItem(page).getAttribute("aria-current")).toBe("page");
    unmount();
  }
});

test("opening a connection shows it in place under Ticket sources, and Back and Escape return to the list", async () => {
  vi.mocked(sourcesClient.list).mockResolvedValue([connected]);
  vi.mocked(sourcesClient.configurationSummary).mockResolvedValue([]);
  vi.mocked(sourcesClient.checkConnection).mockResolvedValue({
    account: "octo",
  });
  render(<Settings initial="ticket-sources" />);
  await act(async () => {});
  fireEvent.click(await screen.findByRole("button", { name: "Open GitHub" }));
  expect(
    await screen.findByRole("heading", { level: 1, name: "GitHub" }),
  ).toBeTruthy();
  // The sidebar keeps the parent selected and gains no entry of its own.
  expect(navItem("Ticket sources").getAttribute("aria-current")).toBe("page");
  expect(
    screen.getByRole("navigation", { name: "Breadcrumb" }).textContent,
  ).toBe("ConnectionsTicket sourcesGitHub");
  fireEvent.click(
    screen.getByRole("button", { name: "Back to Ticket sources" }),
  );
  expect(
    await screen.findByRole("heading", { level: 1, name: "Ticket sources" }),
  ).toBeTruthy();

  fireEvent.click(await screen.findByRole("button", { name: "Open GitHub" }));
  await screen.findByRole("heading", { level: 1, name: "GitHub" });
  fireEvent.keyDown(document.body, { key: "Escape" });
  expect(
    await screen.findByRole("heading", { level: 1, name: "Ticket sources" }),
  ).toBeTruthy();
  expect(navItem("Ticket sources").getAttribute("aria-current")).toBe("page");
});

test("a link that names a connection lands on it in place, under Ticket sources", async () => {
  vi.mocked(sourcesClient.list).mockResolvedValue([connected]);
  vi.mocked(sourcesClient.configurationSummary).mockResolvedValue([]);
  vi.mocked(sourcesClient.checkConnection).mockResolvedValue({
    account: "octo",
  });
  render(<Settings initial="source-github" />);
  await act(async () => {});
  expect(
    await screen.findByRole("heading", { level: 1, name: "GitHub" }),
  ).toBeTruthy();
  expect(navItem("Ticket sources").getAttribute("aria-current")).toBe("page");
  expect(
    screen.getByRole("button", { name: "Back to Ticket sources" }),
  ).toBeTruthy();
});

test("the Needs setup dot is read at startup, so Settings opens with it already shown", async () => {
  vi.mocked(cliClient.check).mockResolvedValue({ ...installed, found: false });
  const view = render(
    <SettingsStateProvider active={false}>{null}</SettingsStateProvider>,
    { wrapper: TestReads },
  );
  await act(async () => {});
  expect(cliClient.check).toHaveBeenCalledTimes(1);
  // Opening reads again; the dot stays while that reading is still out.
  vi.mocked(cliClient.check).mockReturnValue(new Promise(() => {}));
  view.rerender(
    <SettingsStateProvider active>
      <SettingsNav onBack={() => {}} />
    </SettingsStateProvider>,
  );
  expect(cliClient.check).toHaveBeenCalledTimes(2);
  expect(
    within(navItem("Command line")).getByRole("img", { name: "Needs setup" }),
  ).toBeTruthy();
});

test("Command line and Agent skills carry a Needs setup dot until they are set up", async () => {
  vi.mocked(cliClient.check).mockResolvedValue({ ...installed, found: false });
  vi.mocked(agentSkillsClient.list).mockResolvedValue([
    {
      id: "claude",
      name: "Claude Code",
      detected: true,
      state: "not_installed",
      path: "/s",
    },
  ] as never);
  render(<Settings />);
  await act(async () => {});
  expect(
    within(navItem("Command line")).getByRole("img", { name: "Needs setup" }),
  ).toBeTruthy();
  expect(
    within(navItem("Agent skills")).getByRole("img", { name: "Needs setup" }),
  ).toBeTruthy();
  expect(within(navItem("Attention")).queryByRole("img")).toBeNull();
});

test("an older reading of the command line or the skills that answers last does not replace the newer one", async () => {
  let lateCli: (status: CliStatus) => void = () => {};
  let lateSkills: (agents: never) => void = () => {};
  vi.mocked(cliClient.check)
    .mockReturnValueOnce(
      new Promise<CliStatus>((resolve) => {
        lateCli = resolve;
      }),
    )
    .mockResolvedValue(installed);
  vi.mocked(agentSkillsClient.list)
    .mockReturnValueOnce(
      new Promise((resolve) => {
        lateSkills = resolve as (agents: never) => void;
      }),
    )
    .mockResolvedValue([]);
  render(<Settings />);
  await act(async () => {});
  // The window regains focus: a second reading, which answers first.
  await act(async () => {
    window.dispatchEvent(new Event("focus"));
  });
  // The first one answers last, with what was true before.
  await act(async () => {
    lateCli({ ...installed, found: false });
    lateSkills([
      {
        id: "claude",
        name: "Claude Code",
        detected: true,
        state: "not_installed",
        path: "/s",
      },
    ] as never);
  });
  expect(within(navItem("Command line")).queryByRole("img")).toBeNull();
  expect(within(navItem("Agent skills")).queryByRole("img")).toBeNull();
});

test("a set-up command line shows no dot", async () => {
  render(<Settings />);
  await act(async () => {});
  expect(within(navItem("Command line")).queryByRole("img")).toBeNull();
});

test("below 768px the nav is a sheet opened from the page name in the panel bar", async () => {
  vi.spyOn(window, "matchMedia").mockImplementation(
    (query: string) =>
      ({
        matches: query === "(width < 768px)",
        media: query,
        addEventListener: () => {},
        removeEventListener: () => {},
      }) as unknown as MediaQueryList,
  );
  render(<Settings />);
  await act(async () => {});
  // No strip of chips above the page: the nav waits in the sheet.
  expect(screen.queryByRole("complementary", { name: "Settings" })).toBeNull();
  fireEvent.click(
    screen.getByRole("button", { name: /^Appearance, Settings sections/ }),
  );
  const sheet = await screen.findByRole("dialog", { name: "Settings" });
  fireEvent.click(within(sheet).getByRole("button", { name: /^Backups/ }));
  expect(screen.queryByRole("dialog", { name: "Settings" })).toBeNull();
  expect(
    screen.getByRole("button", {
      name: /^Backups & export, Settings sections/,
    }),
  ).toBeTruthy();
});

function onPlatform(platform: string) {
  vi.spyOn(navigator, "platform", "get").mockReturnValue(platform);
}

const field = () => screen.getByRole("searchbox", { name: "Search settings" });

test("on macOS only Cmd+F focuses the search field; Ctrl+F stays the terminal's forward-one-character", async () => {
  onPlatform("MacIntel");
  render(<Settings initial="about" />);
  await act(async () => {});
  fireEvent.keyDown(window, { key: "f", ctrlKey: true });
  expect(document.activeElement).not.toBe(field());
  fireEvent.keyDown(window, { key: "f", metaKey: true });
  expect(document.activeElement).toBe(field());
});

test("elsewhere only Ctrl+F focuses the search field; the Windows key does not", async () => {
  onPlatform("Win32");
  render(<Settings initial="about" />);
  await act(async () => {});
  fireEvent.keyDown(window, { key: "f", metaKey: true });
  expect(document.activeElement).not.toBe(field());
  fireEvent.keyDown(window, { key: "f", ctrlKey: true });
  expect(document.activeElement).toBe(field());
});

test("below 768px Cmd+F opens the nav sheet and focuses the search field in it", async () => {
  onPlatform("MacIntel");
  vi.spyOn(window, "matchMedia").mockImplementation(
    (query: string) =>
      ({
        matches: query === "(width < 768px)",
        media: query,
        addEventListener: () => {},
        removeEventListener: () => {},
      }) as unknown as MediaQueryList,
  );
  render(<Settings initial="about" />);
  await act(async () => {});
  // The field lives in the sheet, which is closed.
  expect(screen.queryByRole("searchbox")).toBeNull();
  fireEvent.keyDown(window, { key: "f", metaKey: true });
  const sheet = await screen.findByRole("dialog", { name: "Settings" });
  await vi.waitFor(() => expect(document.activeElement).toBe(field()));
  const navItem = within(sheet).getByRole("button", { name: "About" });
  navItem.focus();
  expect(fireEvent.keyDown(navItem, { key: "f", metaKey: true })).toBe(false);
  expect(document.activeElement).toBe(field());
});

test("Settings leaves Cmd+F to the focused dialog", async () => {
  onPlatform("MacIntel");
  render(
    <>
      <Settings initial="about" />
      <div role="dialog" aria-label="Editor">
        <textarea aria-label="Body" />
      </div>
    </>,
  );
  await act(async () => {});
  const editor = screen.getByRole("textbox", { name: "Body" });
  editor.focus();
  expect(fireEvent.keyDown(editor, { key: "f", metaKey: true })).toBe(true);
  expect(document.activeElement).toBe(editor);
});

test("the narrow Settings search shows results in its sheet until the user opens one", async () => {
  onPlatform("Win32");
  vi.spyOn(window, "matchMedia").mockImplementation(
    (query: string) =>
      ({
        matches: query === "(width < 768px)",
        media: query,
        addEventListener: () => {},
        removeEventListener: () => {},
      }) as unknown as MediaQueryList,
  );
  render(<Settings initial="about" />);
  await act(async () => {});
  fireEvent.keyDown(window, { key: "f", ctrlKey: true });
  const sheet = await screen.findByRole("dialog", { name: "Settings" });
  fireEvent.change(field(), { target: { value: "unmatchable" } });
  expect(await within(sheet).findByText("No results.")).toBeTruthy();
  fireEvent.keyDown(field(), { key: "Enter" });
  expect(field()).toBeTruthy();
  fireEvent.keyDown(field(), { key: "Escape" });
  expect(field()).toHaveProperty("value", "");
  expect(within(sheet).getByRole("button", { name: "About" })).toBeTruthy();
  fireEvent.change(field(), { target: { value: "ticket" } });
  const appearance = await within(sheet).findByRole("link", {
    name: /Open tickets.*Appearance/,
  });
  fireEvent.click(appearance);
  expect(screen.queryByRole("dialog", { name: "Settings" })).toBeNull();
  await screen.findByRole("heading", { level: 1, name: "Appearance" });
  await vi.waitFor(() =>
    expect(found()?.textContent).toContain("Open tickets"),
  );
});

test("typing in the search field shows the results in place of the page and selects no entry", async () => {
  render(<Settings initial="about" />);
  await act(async () => {});
  fireEvent.change(field(), { target: { value: "backup" } });
  expect(
    await screen.findByRole("heading", {
      name: /^\d+ settings match “backup”$/,
    }),
  ).toBeTruthy();
  expect(
    within(screen.getByRole("navigation", { name: "Settings sections" }))
      .getAllByRole("button")
      .filter((button) => button.getAttribute("aria-current") === "page"),
  ).toHaveLength(0);
});

/** What a page marks as the setting Search brought the person to. */
const found = () => document.querySelector("[data-found]");

test("Enter opens the first result's page and highlights that setting for three seconds", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  try {
    render(<Settings initial="about" />);
    await act(async () => {});
    fireEvent.change(field(), { target: { value: "theme" } });
    await screen.findByRole("heading", { name: /settings? match/ });
    fireEvent.keyDown(field(), { key: "Enter" });
    await screen.findByRole("heading", { level: 1, name: "Appearance" });
    await vi.waitFor(() => expect(found()).not.toBeNull());
    expect(found()?.textContent).toContain("Theme");
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2900);
    });
    expect(found()).not.toBeNull();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(200);
    });
    expect(found()).toBeNull();
  } finally {
    vi.useRealTimers();
  }
});

test("the arrows choose another result and Enter opens that one", async () => {
  render(<Settings initial="about" />);
  await act(async () => {});
  fireEvent.change(field(), { target: { value: "backup" } });
  await screen.findByRole("heading", { name: /settings? match/ });
  const links = screen.getAllByRole("link");
  fireEvent.keyDown(field(), { key: "ArrowDown" });
  expect(links[1]?.getAttribute("aria-current")).toBe("true");
  const title = links[1]?.querySelector(
    ".settings-list-row-title",
  )?.textContent;
  fireEvent.keyDown(field(), { key: "Enter" });
  await screen.findByRole("heading", { level: 1, name: "Backups & export" });
  await vi.waitFor(() => expect(found()).not.toBeNull());
  expect(found()?.textContent).toContain(title ?? "never");
});

test("a connection's result opens Ticket sources and shows its row", async () => {
  let receiveConnections!: (entries: (typeof connected)[]) => void;
  vi.mocked(sourcesClient.list).mockReturnValue(
    new Promise((resolve) => {
      receiveConnections = resolve;
    }),
  );
  render(<Settings initial="about" />);
  await act(async () => {});
  fireEvent.change(field(), { target: { value: "github" } });
  await screen.findByRole("heading", { name: /settings? match/ });

  receiveConnections([connected]);
  await waitFor(() => {
    const github = screen.getByRole("link", { name: /^GitHub/ });
    expect(github.getAttribute("aria-current")).toBe("true");
    // Press Enter as soon as the asynchronous result becomes selected.
    field().dispatchEvent(
      new KeyboardEvent("keydown", { key: "Enter", bubbles: true }),
    );
  });

  await screen.findByRole("heading", { level: 1, name: "Ticket sources" });
  await vi.waitFor(() =>
    expect(found()?.getAttribute("role")).toBe("listitem"),
  );
  expect(found()?.textContent).toContain("GitHub");
});

test("searching for GitHub CLI sign-in opens Source Control", async () => {
  render(<Settings initial="about" />);
  await act(async () => {});
  fireEvent.change(field(), { target: { value: "github cli" } });
  await screen.findByRole("link", { name: /^Source Control/ });
  fireEvent.keyDown(field(), { key: "Enter" });
  await screen.findByRole("heading", { level: 1, name: "Source Control" });
  expect(navItem("Source Control").getAttribute("aria-current")).toBe("page");
});

test("a setting that was asked for is not shown on a later visit to its page", async () => {
  render(<Settings initial="about" />);
  await act(async () => {});
  fireEvent.change(field(), { target: { value: "theme" } });
  await screen.findByRole("heading", { name: /settings? match/ });
  fireEvent.keyDown(field(), { key: "Enter" });
  await screen.findByRole("heading", { level: 1, name: "Appearance" });
  await vi.waitFor(() => expect(found()).not.toBeNull());
  fireEvent.click(navItem("Attention"));
  await screen.findByRole("heading", { level: 1, name: "Attention" });
  fireEvent.click(navItem("Appearance"));
  await screen.findByRole("heading", { level: 1, name: "Appearance" });
  expect(found()).toBeNull();
});

test("clearing the search field returns to the page the search came from", async () => {
  render(<Settings initial="attention" />);
  await act(async () => {});
  fireEvent.change(field(), { target: { value: "backup" } });
  await screen.findByRole("heading", { name: /settings? match/ });
  fireEvent.keyDown(field(), { key: "Escape" });
  expect((field() as HTMLInputElement).value).toBe("");
  await screen.findByRole("heading", { level: 1, name: "Attention" });
});

test("the search field can be cleared with a button", async () => {
  render(<Settings initial="attention" />);
  await act(async () => {});
  fireEvent.change(field(), { target: { value: "backup" } });
  await screen.findByRole("heading", { name: /settings? match/ });
  fireEvent.click(screen.getByRole("button", { name: "Clear search" }));
  expect((field() as HTMLInputElement).value).toBe("");
});

test("SettingsNav truncates a long Back to origin label on one line", () => {
  const origin = "CSV export: what to include in every quarterly audit report";
  render(
    <SettingsStateProvider active>
      <SettingsNav origin={origin} onBack={() => {}} />
    </SettingsStateProvider>,
    { wrapper: TestReads },
  );
  const back = screen.getByRole("button", { name: `Back to ${origin}` });
  const label = back.querySelector(".settings-nav-label");
  expect(label?.textContent).toBe(`Back to ${origin}`);
});

test("searching Computers and Stop syncing on connected Workspace sync highlights the exact rail stops across repeated searches", async () => {
  render(<Settings initial="about" sync={syncStatus()} />);
  await act(async () => {});

  fireEvent.change(field(), { target: { value: "computers" } });
  await screen.findByRole("link", { name: /^Computers/ });
  fireEvent.keyDown(field(), { key: "Enter" });
  await screen.findByRole("heading", { level: 1, name: "Workspace sync" });
  await vi.waitFor(() =>
    expect(found()?.getAttribute("data-setting")).toBe("Computers"),
  );
  expect(found()?.textContent).toContain("Laptop");
  expect(found()?.textContent).toContain("Rename…");

  // Repeat search directly for the second stop on the same rail.
  fireEvent.change(field(), { target: { value: "stop syncing" } });
  await screen.findByRole("link", {
    name: /^Stop syncing on this computer/,
  });
  fireEvent.keyDown(field(), { key: "Enter" });
  await screen.findByRole("heading", { level: 1, name: "Workspace sync" });
  await vi.waitFor(() =>
    expect(found()?.getAttribute("data-setting")).toBe(
      "Stop syncing on this computer",
    ),
  );
  expect(found()?.textContent).toContain("Google Drive");
  expect(found()?.textContent).toContain("Disconnect…");
  expect(document.querySelectorAll("[data-found]")).toHaveLength(1);

  // Repeat search for an options row under the rail.
  fireEvent.change(field(), { target: { value: "check for changes" } });
  await screen.findByRole("link", { name: /^Check for changes every/ });
  fireEvent.keyDown(field(), { key: "Enter" });
  await screen.findByRole("heading", { level: 1, name: "Workspace sync" });
  await vi.waitFor(() =>
    expect(found()?.textContent).toContain("Check for changes every"),
  );
});

test("disconnected Workspace sync does not falsely offer Stop syncing or Computers in search", async () => {
  render(<Settings initial="about" sync={notConnected()} />);
  await act(async () => {});

  fireEvent.change(field(), { target: { value: "stop syncing" } });
  expect(
    await screen.findByText("No settings match “stop syncing”"),
  ).toBeTruthy();
  expect(screen.queryByRole("link")).toBeNull();

  fireEvent.change(field(), { target: { value: "sync" } });
  const syncLink = await screen.findByRole("link", {
    name: /^Workspace sync/,
  });
  expect(screen.queryByRole("link", { name: /^Computers/ })).toBeNull();
  expect(
    screen.queryByRole("link", { name: /^Stop syncing on this computer/ }),
  ).toBeNull();
  fireEvent.click(syncLink);
  await screen.findByRole("heading", { level: 1, name: "Workspace sync" });
  expect(screen.getByText("Start or join")).toBeTruthy();
});

test("macOS search reaches Screen Recording permission while Windows omits it", async () => {
  vi.spyOn(defaultQuickCaptureClient, "settings").mockResolvedValue({
    trayEnabled: true,
    keepInTrayOnClose: true,
    shortcut: "Alt+Shift+T",
  });
  vi.spyOn(defaultQuickCaptureClient, "shortcutStatus").mockResolvedValue({
    configured: "Alt+Shift+T",
    active: true,
    error: null,
  });
  vi.spyOn(
    defaultQuickCaptureClient,
    "screenCapturePermission",
  ).mockResolvedValue({ supported: true, status: "unknown" });

  onPlatform("MacIntel");
  const macView = render(<Settings initial="about" />);
  await act(async () => {});
  fireEvent.change(field(), { target: { value: "screen recording" } });
  await screen.findByRole("link", { name: /^Screen Recording permission/ });
  fireEvent.keyDown(field(), { key: "Enter" });
  await screen.findByRole("heading", { level: 1, name: "Quick capture" });
  await vi.waitFor(() =>
    expect(found()?.textContent).toContain("Screen Recording permission"),
  );
  macView.unmount();

  onPlatform("Win32");
  render(<Settings initial="about" />);
  await act(async () => {});
  fireEvent.change(field(), { target: { value: "screen recording" } });
  expect(
    await screen.findByText("No settings match “screen recording”"),
  ).toBeTruthy();
  expect(screen.queryByRole("link")).toBeNull();

  // Other Quick capture settings remain reachable by keyboard on Windows.
  fireEvent.change(field(), { target: { value: "open quick capture" } });
  await screen.findByRole("link", { name: /^Open Quick Capture/ });
  fireEvent.keyDown(field(), { key: "Enter" });
  await screen.findByRole("heading", { level: 1, name: "Quick capture" });
  await vi.waitFor(() =>
    expect(found()?.textContent).toContain("Open Quick Capture"),
  );
});

test("repeated keyboard searches across different pages highlight each destination cleanly", async () => {
  render(<Settings initial="about" />);
  await act(async () => {});

  fireEvent.change(field(), { target: { value: "backup" } });
  await screen.findByRole("heading", { name: /settings? match/ });
  fireEvent.keyDown(field(), { key: "ArrowDown" });
  const secondTitle = screen
    .getAllByRole("link")[1]
    ?.querySelector(".settings-list-row-title")?.textContent;
  fireEvent.keyDown(field(), { key: "Enter" });
  await screen.findByRole("heading", { level: 1, name: "Backups & export" });
  await vi.waitFor(() =>
    expect(found()?.textContent).toContain(secondTitle ?? "never"),
  );

  fireEvent.change(field(), { target: { value: "open links" } });
  await screen.findByRole("link", { name: /^Open links/ });
  fireEvent.keyDown(field(), { key: "Enter" });
  await screen.findByRole("heading", { level: 1, name: "Browser" });
  await vi.waitFor(() => expect(found()?.textContent).toContain("Open links"));
  expect(document.querySelectorAll("[data-found]")).toHaveLength(1);
});
