// @vitest-environment jsdom
import { useState } from "react";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RestorePointsProvider } from "@/features/backups/RestorePointsProvider";
import { BrowserPage } from "@/features/settings/pages/BrowserPage";
import { SettingsNav } from "@/features/settings/SettingsNav";
import { SettingsStateProvider } from "@/features/settings/settings-state";
import { SettingsView } from "@/features/settings/SettingsView";
import type { SettingsPageId } from "@/features/settings/settings-sections";
import type { AgentBrowserSettings } from "@/lib/api/agent-browser-settings";
import { agentSkillsClient } from "@/lib/api/agent-skills";
import { BridgeFailure } from "@/lib/api/bridge-failure";
import { browserClient } from "@/lib/api/browser";
import { browserSupportClient } from "@/lib/api/browser-support";
import { cliClient } from "@/lib/api/cli";
import { sourcesClient } from "@/lib/api/sources";
import { workspaceClient } from "@/lib/api/workspace";
import { loadPreferences } from "@/lib/preferences";
import { TestReads } from "@/lib/workspace-reads/testing";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (command: string) => {
    if (command === "browser_is_supported") return true;
    if (command === "workspace_instructions")
      return {
        active_guide_id: null,
        guides: [],
        trashed_guide: null,
        topics: [],
      };
    return 104857600;
  }),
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

beforeEach(() => {
  vi.mocked(cliClient.check).mockResolvedValue({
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
  });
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
});

afterEach(() => {
  cleanup();
  localStorage.clear();
  vi.restoreAllMocks();
});

function SettingsHarness({
  initial = "appearance",
}: {
  initial?: SettingsPageId;
}) {
  const [selected, setSelected] = useState<SettingsPageId>(initial);
  return (
    <TestReads>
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
    </TestReads>
  );
}

function clientWith(
  overrides: Partial<Parameters<typeof BrowserPage>[0]["client"]> = {},
) {
  return {
    clearBrowsingData: vi.fn(async () => {}),
    listSiteDecisions: vi.fn(async () => []),
    removeSiteDecision: vi.fn(async () => {}),
    ...overrides,
  };
}

test("Clear… asks once; Cancel and Escape preserve sessions without calling clearBrowsingData", async () => {
  const clearBrowsingData = vi.fn(async () => {});
  render(<BrowserPage client={clientWith({ clearBrowsingData })} />);

  expect(
    screen.getByRole("heading", { level: 1, name: "Browser" }),
  ).toBeTruthy();
  expect(
    screen.getByText("Shared by every Browser tab on this computer."),
  ).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Clear…" }));
  const dialog = await screen.findByRole("alertdialog", {
    name: "Clear browsing data?",
  });
  expect(
    within(dialog).getByText(
      "You’ll be signed out of every site in the Browser.",
    ),
  ).toBeTruthy();
  expect(document.activeElement).toBe(
    within(dialog).getByRole("button", { name: "Cancel" }),
  );

  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
  expect(clearBrowsingData).not.toHaveBeenCalled();

  fireEvent.click(screen.getByRole("button", { name: "Clear…" }));
  await screen.findByRole("alertdialog", { name: "Clear browsing data?" });
  fireEvent.keyDown(document.activeElement ?? document.body, {
    key: "Escape",
  });
  await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
  expect(clearBrowsingData).not.toHaveBeenCalled();
});

test("Confirm clears browsing data and reports concise status feedback", async () => {
  let resolveClear!: () => void;
  const clearBrowsingData = vi.fn(
    () =>
      new Promise<void>((resolve) => {
        resolveClear = resolve;
      }),
  );
  render(<BrowserPage client={clientWith({ clearBrowsingData })} />);

  fireEvent.click(screen.getByRole("button", { name: "Clear…" }));
  const dialog = await screen.findByRole("alertdialog", {
    name: "Clear browsing data?",
  });
  fireEvent.click(within(dialog).getByRole("button", { name: "Clear" }));
  expect(clearBrowsingData).toHaveBeenCalledTimes(1);

  await act(async () => {
    resolveClear();
  });
  await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
  expect(screen.getByRole("status").textContent).toContain("Cleared");
});

test("clear failure stays in the confirm popover with inline error and retry", async () => {
  const clearBrowsingData = vi
    .fn<() => Promise<void>>()
    .mockRejectedValueOnce(new Error("store locked"))
    .mockResolvedValueOnce(undefined);
  render(<BrowserPage client={clientWith({ clearBrowsingData })} />);

  fireEvent.click(screen.getByRole("button", { name: "Clear…" }));
  const dialog = await screen.findByRole("alertdialog", {
    name: "Clear browsing data?",
  });
  fireEvent.click(within(dialog).getByRole("button", { name: "Clear" }));

  const alert = await within(dialog).findByRole("alert");
  expect(alert.textContent).toContain("Couldn't clear browsing data");
  expect(clearBrowsingData).toHaveBeenCalledTimes(1);

  fireEvent.click(within(alert).getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
  expect(clearBrowsingData).toHaveBeenCalledTimes(2);
  expect(screen.getByRole("status").textContent).toContain("Cleared");
});

test("Open links radio group uses small previews, defaults to Ask each time, and persists changes per computer", () => {
  const clearBrowsingData = vi.fn(async () => {});
  const { unmount } = render(
    <BrowserPage client={clientWith({ clearBrowsingData })} />,
  );

  const group = screen.getByRole("radiogroup", { name: "Open links" });
  expect(group.getAttribute("data-variant")).toBe("preview");
  expect(group.closest(".pic-choices")).toBeTruthy();

  const ask = within(group).getByRole("radio", { name: /Ask each time/ });
  const inApp = within(group).getByRole("radio", { name: /In ticketd/ });
  const external = within(group).getByRole("radio", {
    name: /In your browser/,
  });

  expect(within(inApp).getByText("Opens in the Tabs panel.")).toBeTruthy();
  for (const tile of [ask, inApp, external]) {
    const picture = tile.querySelector(
      '[data-slot="choice-tile-preview"] > .pic-stage[data-picture="link"]',
    );
    expect(picture?.getAttribute("aria-hidden")).toBe("true");
    expect(picture?.querySelector("svg.pic-window")).toBeTruthy();
  }

  expect(ask.getAttribute("aria-checked")).toBe("true");
  expect(inApp.getAttribute("aria-checked")).toBe("false");
  expect(external.getAttribute("aria-checked")).toBe("false");
  expect(loadPreferences().browserOpenLinks).toBe("ask");

  fireEvent.click(inApp);
  expect(inApp.getAttribute("aria-checked")).toBe("true");
  expect(loadPreferences().browserOpenLinks).toBe("in-app");

  fireEvent.click(external);
  expect(external.getAttribute("aria-checked")).toBe("true");
  expect(loadPreferences().browserOpenLinks).toBe("external");

  // Persisted across remount.
  unmount();
  render(<BrowserPage client={clientWith({ clearBrowsingData })} isWindows />);
  expect(
    screen.getByText(
      "Links in Chats, tickets and Documents. Ctrl-click always opens your browser.",
    ),
  ).toBeTruthy();
  const remounted = screen.getByRole("radiogroup", { name: "Open links" });
  expect(
    within(remounted)
      .getByRole("radio", { name: /In your browser/ })
      .getAttribute("aria-checked"),
  ).toBe("true");
});

test("Open links reports an error and keeps the previous choice when storage fails", () => {
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("quota");
  });
  render(<BrowserPage client={clientWith()} />);

  const group = screen.getByRole("radiogroup", { name: "Open links" });
  fireEvent.click(within(group).getByRole("radio", { name: /In ticketd/ }));

  const section = screen.getByRole("region", { name: "Open links" });
  expect(within(section).getByRole("alert").textContent).toContain(
    "Couldn’t save the Open links choice.",
  );
  expect(
    within(group)
      .getByRole("radio", { name: /Ask each time/ })
      .getAttribute("aria-checked"),
  ).toBe("true");
});

test("Settings shows Browser in Preferences and Search when supported", async () => {
  vi.spyOn(browserClient, "isSupported").mockResolvedValue(true);
  render(<SettingsHarness />);
  await act(async () => {});

  const nav = screen.getByRole("navigation", { name: "Settings sections" });
  const browserButton = within(nav).getByRole("button", { name: /^Browser/ });
  fireEvent.click(browserButton);
  expect(
    screen.getByRole("heading", { level: 1, name: "Browser" }),
  ).toBeTruthy();

  const search = screen.getByRole("searchbox", { name: "Search settings" });
  fireEvent.change(search, { target: { value: "clear browsing data" } });
  expect(
    await screen.findByRole("link", { name: /Clear browsing data/i }),
  ).toBeTruthy();

  fireEvent.change(search, { target: { value: "open links" } });
  expect(await screen.findByRole("link", { name: /Open links/i })).toBeTruthy();
});

test("Settings hides Browser from nav, search, and routing on Linux", async () => {
  vi.spyOn(browserSupportClient, "isSupported").mockResolvedValue(false);
  render(<SettingsHarness initial="browser" />);

  await waitFor(() => {
    const nav = screen.getByRole("navigation", { name: "Settings sections" });
    expect(within(nav).queryByRole("button", { name: /^Browser/ })).toBeNull();
  });

  // Attempting to open Browser directly falls back to Appearance.
  await waitFor(() => {
    expect(
      screen.getByRole("heading", { level: 1, name: "Appearance" }),
    ).toBeTruthy();
  });
  expect(
    screen.queryByRole("heading", { level: 1, name: "Browser" }),
  ).toBeNull();

  // Searching Browser keywords yields no Browser results on Linux.
  const search = screen.getByRole("searchbox", { name: "Search settings" });
  fireEvent.change(search, { target: { value: "clear browsing data" } });
  await waitFor(() => {
    expect(
      screen.queryByRole("link", { name: /Clear browsing data/i }),
    ).toBeNull();
  });

  fireEvent.change(search, { target: { value: "open links" } });
  await waitFor(() => {
    expect(screen.queryByRole("link", { name: /Open links/i })).toBeNull();
  });
});

test("Site permissions: an empty list shows one quiet line", async () => {
  render(<BrowserPage client={clientWith()} />);
  expect(
    await screen.findByText("Sites you allow or block appear here."),
  ).toBeTruthy();
});

test("Site permissions: decisions are grouped by site and remove calls the command", async () => {
  let list = [
    {
      origin: "https://meet.google.com",
      kind: "camera" as const,
      scheme: null,
      allowed: true,
    },
    {
      origin: "https://meet.google.com",
      kind: "external-app" as const,
      scheme: "zoommtg",
      allowed: true,
    },
    {
      origin: "https://example.com",
      kind: "location" as const,
      scheme: null,
      allowed: false,
    },
  ];
  const removeSiteDecision = vi.fn(async () => {
    list = list.slice(1);
  });
  render(
    <BrowserPage
      client={clientWith({
        listSiteDecisions: vi.fn(async () => list),
        removeSiteDecision,
      })}
    />,
  );

  expect(await screen.findByText("Camera · Allowed")).toBeTruthy();
  expect(screen.getByText("Opens zoommtg: links · Always")).toBeTruthy();
  expect(screen.getByText("Location · Blocked")).toBeTruthy();
  expect(
    screen.getByRole("heading", { level: 3, name: "meet.google.com" }),
  ).toBeTruthy();
  expect(screen.getAllByRole("heading", { level: 3 })).toHaveLength(2);
  expect(screen.getByText(/also clears these/)).toBeTruthy();

  fireEvent.click(
    screen.getByRole("button", {
      name: "Remove Camera · Allowed for meet.google.com",
    }),
  );
  expect(removeSiteDecision).toHaveBeenCalledWith(
    "https://meet.google.com",
    "camera",
    null,
  );
  await waitFor(() =>
    expect(screen.queryByText("Camera · Allowed")).toBeNull(),
  );
});

type Program = AgentBrowserSettings["program"];
const program = (state: Program["state"] = { state: "ready" }): Program => ({
  version: "160.0.8195.19",
  size: 143_464_693,
  state,
});

function agentsWith(
  first: Omit<AgentBrowserSettings, "program"> & { program?: Program },
) {
  const start = { program: program(), ...first };
  let now: AgentBrowserSettings = start;
  let tell: (settings: AgentBrowserSettings) => void = () => {};
  return {
    read: vi.fn(async () => now),
    turn: vi.fn(async (on: boolean) => (now = { ...now, on })),
    forget: vi.fn(async (origin: string) => {
      now = { ...now, sites: now.sites.filter((s) => s.origin !== origin) };
      return now;
    }),
    listen: vi.fn(async (handler: typeof tell) => {
      tell = handler;
      return () => {};
    }),
    change: (next: AgentBrowserSettings) => act(() => tell((now = next))),
  };
}

const site = (port: number, pictures = false) => ({
  origin: `http://localhost:${port}`,
  may: "look" as const,
  pictures,
});
const agentsSwitch = () =>
  screen.findByRole("switch", { name: "Let agents use a browser" });

test("Agents is absent where ticketd has no browser for them", async () => {
  const agents = agentsWith({ available: false, on: true, sites: [site(1)] });
  render(<BrowserPage client={clientWith()} agents={agents} />);

  await waitFor(() => expect(agents.read).toHaveBeenCalled());
  await act(async () => {});
  expect(screen.queryByRole("heading", { name: "Agents" })).toBeNull();
});

test("Agents follows a yes from a Chat, and Remove hands the focus on", async () => {
  const agents = agentsWith({ available: true, on: false, sites: [site(1)] });
  render(<BrowserPage client={clientWith()} agents={agents} />);

  const toggle = await agentsSwitch();
  expect(toggle.getAttribute("aria-checked")).toBe("false");
  expect(screen.queryByText("localhost:1")).toBeNull();
  fireEvent.click(toggle);
  expect(await screen.findByText("localhost:1")).toBeTruthy();

  agents.change({
    available: true,
    on: true,
    sites: [site(1), site(2), site(3, true)],
    program: program(),
  });
  expect(screen.getByText("Look only, with pictures")).toBeTruthy();
  agents.change({
    available: true,
    on: true,
    sites: [site(1), site(2)],
    program: program(),
  });
  expect(screen.getAllByText("Look only")).toHaveLength(2);

  // The second click of a double click lands on the next site.
  fireEvent.click(screen.getByRole("button", { name: "Remove localhost:2" }), {
    detail: 2,
  });
  expect(agents.forget).not.toHaveBeenCalled();

  const remove = (port: number) => {
    const button = screen.getByRole("button", {
      name: `Remove localhost:${port}`,
    });
    button.focus();
    fireEvent.click(button);
  };
  remove(1);
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Remove localhost:2" }),
    ),
  );
  remove(2);
  await waitFor(() => expect(document.activeElement).toBe(toggle));
  expect(screen.queryByText("Look only")).toBeNull();
  expect(agents.forget.mock.calls).toEqual([
    ["http://localhost:1"],
    ["http://localhost:2"],
  ]);
});

test("a change of Agents that fails shows what counts now and says why", async () => {
  const agents = agentsWith({ available: true, on: false, sites: [] });
  agents.turn.mockRejectedValueOnce(
    new BridgeFailure(
      "not_saved",
      "Browser Use stays off, because ticketd could not save that.",
    ),
  );
  render(<BrowserPage client={clientWith()} agents={agents} />);

  const toggle = await agentsSwitch();
  fireEvent.click(toggle);
  expect((await screen.findByRole("alert")).textContent).toContain(
    "Browser Use stays off, because ticketd could not save that.",
  );
  expect(toggle.getAttribute("aria-checked")).toBe("false");
  expect(agents.read).toHaveBeenCalledTimes(2);
});

const DOWNLOADS =
  "Only for sites you allow. Turning it on downloads a browser from Google (143 MB).";
const downloading = (done: number) =>
  program({ state: "downloading", done, total: 143_464_693 });
const row = () =>
  screen.getByText("Browser program").closest("div[data-variant]")!;
const announced = () =>
  screen
    .getByRole("heading", { name: "Agents" })
    .closest("section")!
    .querySelector('[role="status"]')!.textContent;

test("Agents says what turning on downloads, and how far the browser is", async () => {
  const agents = agentsWith({
    available: true,
    on: false,
    sites: [],
    program: program({ state: "missing" }),
  });
  render(<BrowserPage client={clientWith()} agents={agents} />);

  await agentsSwitch();
  expect(screen.getByText(DOWNLOADS)).toBeTruthy();
  expect(screen.queryByText("Browser program")).toBeNull();

  const show = (next: Program) =>
    agents.change({ available: true, on: true, sites: [], program: next });
  show(downloading(62_900_000));
  expect(screen.queryByText(DOWNLOADS)).toBeNull();
  expect(row().textContent).toContain(
    "Downloading Chromium 160 · 62 of 143 MB",
  );
  expect(
    within(row() as HTMLElement)
      .getByRole("progressbar", { name: "Download progress" })
      .getAttribute("aria-valuenow"),
  ).toBe("43");
  expect(announced()).toBe("Downloading Chromium 160");
  show(downloading(90_000_000));
  expect(row().textContent).toContain("90 of 143 MB");
  expect(announced()).toBe("Downloading Chromium 160");

  show(program({ state: "checking" }));
  expect(row().textContent).toContain("Checking Chromium 160…");
  expect(announced()).toBe("Checking Chromium 160");
  show(program());
  expect(row().textContent).toContain("Chromium 160 · Ready");
  expect(announced()).toBe("Chromium 160 is ready");
  expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();

  agents.change({ available: true, on: false, sites: [], program: program() });
  expect(screen.getByText("Only for sites you allow.")).toBeTruthy();
  expect(screen.queryByText("Browser program")).toBeNull();
});

test("a reply that comes after a newer event is dropped", async () => {
  const failed = program({ state: "failed", why: "You are offline." });
  const settings = { available: true, on: true, sites: [] };
  const agents = agentsWith({ ...settings, program: failed });
  let reply!: (late: AgentBrowserSettings) => void;
  agents.turn.mockReturnValueOnce(new Promise((resolve) => (reply = resolve)));
  render(<BrowserPage client={clientWith()} agents={agents} />);

  await agentsSwitch();
  fireEvent.click(screen.getByRole("button", { name: "Try again" }));
  agents.change({ ...settings, program: failed });
  await act(async () => reply({ ...settings, program: downloading(0) }));

  expect(row().textContent).toContain("You are offline.");
  expect(screen.getByRole("button", { name: "Try again" })).toBeTruthy();
});

test("Try again turns on once more and hands the focus to the switch", async () => {
  const why = "npm refused the download. Try again later.";
  const agents = agentsWith({
    available: true,
    on: true,
    sites: [],
    program: program({ state: "failed", why }),
  });
  agents.turn.mockResolvedValueOnce({
    available: true,
    on: true,
    sites: [],
    program: downloading(0),
  });
  render(<BrowserPage client={clientWith()} agents={agents} />);

  const toggle = await agentsSwitch();
  expect(row().textContent).toContain(why);
  expect(announced()).toBe(why);
  const retry = screen.getByRole("button", { name: "Try again" });
  retry.focus();
  fireEvent.click(retry);

  await waitFor(() => expect(document.activeElement).toBe(toggle));
  expect(agents.turn).toHaveBeenCalledExactlyOnceWith(true);
  expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
});
