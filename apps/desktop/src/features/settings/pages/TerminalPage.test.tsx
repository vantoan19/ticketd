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
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RestorePointsProvider } from "@/features/backups/RestorePointsProvider";
import { TerminalPage } from "@/features/settings/pages/TerminalPage";
import { SettingsNav } from "@/features/settings/SettingsNav";
import { SettingsStateProvider } from "@/features/settings/settings-state";
import { SettingsView } from "@/features/settings/SettingsView";
import type { SettingsPageId } from "@/features/settings/settings-sections";
import { agentSkillsClient } from "@/lib/api/agent-skills";
import { browserSupportClient } from "@/lib/api/browser-support";
import { cliClient } from "@/lib/api/cli";
import { sourcesClient } from "@/lib/api/sources";
import { terminalClient, type TerminalSettings } from "@/lib/api/terminal";
import { workspaceClient } from "@/lib/api/workspace";
import { TestReads } from "@/lib/workspace-reads/testing";

vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (command: string) => {
    if (command === "browser_is_supported") return true;
    if (command === "terminal_settings") return { default_folder: null };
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
  vi.mocked(openDialog).mockResolvedValue(null);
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
  vi.clearAllMocks();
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

test("renders default Home folder state without Use home folder action", async () => {
  const settings = vi.fn(async (): Promise<TerminalSettings> => ({
    default_folder: null,
  }));
  const setSettings = vi.fn(async (next: TerminalSettings) => next);

  render(<TerminalPage client={{ settings, setSettings }} />);

  expect(
    screen.getByRole("heading", { level: 1, name: "Terminal" }),
  ).toBeTruthy();
  expect(
    screen.getByText(
      "Choose where a shell starts when the Chat, ticket or Plan has no folder on this computer.",
    ),
  ).toBeTruthy();
  expect(await screen.findByText("Home folder")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Change…" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Use home folder" })).toBeNull();
  expect(settings).toHaveBeenCalledTimes(1);
});

test("Change… opens directory picker, saves chosen folder, and Use home folder resets it", async () => {
  const settings = vi.fn(async (): Promise<TerminalSettings> => ({
    default_folder: null,
  }));
  const setSettings = vi.fn(async (next: TerminalSettings) => next);

  render(<TerminalPage client={{ settings, setSettings }} />);
  await screen.findByText("Home folder");

  // Canceling the picker does not persist any change.
  vi.mocked(openDialog).mockResolvedValueOnce(null);
  fireEvent.click(screen.getByRole("button", { name: "Change…" }));
  await waitFor(() => expect(openDialog).toHaveBeenCalledTimes(1));
  expect(openDialog).toHaveBeenCalledWith({
    directory: true,
    multiple: false,
  });
  expect(setSettings).not.toHaveBeenCalled();
  expect(screen.getByText("Home folder")).toBeTruthy();

  // Choosing a custom folder saves it and shows PathText + Use home folder.
  vi.mocked(openDialog).mockResolvedValueOnce("/Users/alex/Projects");
  fireEvent.click(screen.getByRole("button", { name: "Change…" }));
  await waitFor(() =>
    expect(setSettings).toHaveBeenCalledWith({
      default_folder: "/Users/alex/Projects",
    }),
  );
  expect(await screen.findByText("Projects")).toBeTruthy();
  const pathSlot = document.querySelector('[data-slot="path-text"]');
  expect(pathSlot?.textContent).toBe("~/Projects");

  // Resetting with Use home folder sends null and restores the default Home state.
  const resetButton = screen.getByRole("button", { name: "Use home folder" });
  expect(resetButton.getAttribute("data-variant")).toBe("ghost");
  resetButton.focus();
  fireEvent.click(resetButton);
  await waitFor(() =>
    expect(setSettings).toHaveBeenCalledWith({ default_folder: null }),
  );
  expect(await screen.findByText("Home folder")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Use home folder" })).toBeNull();
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Change…" }),
  );
});

test("shows inline load error with retry and compact save error while preserving previous value", async () => {
  const settings = vi
    .fn<() => Promise<TerminalSettings>>()
    .mockRejectedValueOnce(new Error("prefs unreadable"))
    .mockResolvedValueOnce({ default_folder: "/Users/alex/Work" });
  const setSettings = vi
    .fn<(next: TerminalSettings) => Promise<TerminalSettings>>()
    .mockRejectedValueOnce(new Error("disk full"));

  render(<TerminalPage client={{ settings, setSettings }} />);

  const loadAlert = await screen.findByRole("alert");
  expect(loadAlert.textContent).toContain("Couldn't read terminal settings");
  fireEvent.click(within(loadAlert).getByRole("button", { name: "Retry" }));

  expect(await screen.findByText("Work")).toBeTruthy();
  expect(document.querySelector('[data-slot="path-text"]')?.textContent).toBe(
    "~/Work",
  );

  // Failing to reset keeps the previous custom folder and reports the error.
  fireEvent.click(screen.getByRole("button", { name: "Use home folder" }));
  const saveAlert = await screen.findByRole("alert");
  expect(saveAlert.textContent).toContain(
    "Couldn't reset the default terminal folder",
  );
  expect(screen.getByText("Work")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Use home folder" })).toBeTruthy();
});

test("Settings shows Terminal in Preferences and Search on all platforms including Linux", async () => {
  vi.spyOn(browserSupportClient, "isSupported").mockResolvedValue(false);
  vi.spyOn(terminalClient, "settings").mockResolvedValue({
    default_folder: null,
  });

  render(<SettingsHarness initial="terminal" />);
  await act(async () => {});

  // Browser is hidden on Linux, while Terminal stays visible and routable.
  await waitFor(() => {
    const nav = screen.getByRole("navigation", { name: "Settings sections" });
    expect(within(nav).queryByRole("button", { name: /^Browser/ })).toBeNull();
    expect(within(nav).getByRole("button", { name: /^Terminal/ })).toBeTruthy();
  });

  expect(
    screen.getByRole("heading", { level: 1, name: "Terminal" }),
  ).toBeTruthy();
  expect(await screen.findByText("Home folder")).toBeTruthy();

  // Search finds Default terminal folder on Linux.
  const search = screen.getByRole("searchbox", { name: "Search settings" });
  fireEvent.change(search, { target: { value: "default terminal folder" } });
  expect(
    await screen.findByRole("link", { name: /Default terminal folder/i }),
  ).toBeTruthy();
});
