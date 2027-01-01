// @vitest-environment jsdom
import { act, cleanup, render, screen, within } from "@testing-library/react";
import { RestorePointsProvider } from "@/features/backups/RestorePointsProvider";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { ChatClientContext } from "@/features/chats/client";
import { createMockChatClient } from "@/features/chats/mock-client";
import { defaultQuickCaptureClient } from "@/features/quick-capture/client";
import { SyncStatusProvider } from "@/features/sync/SyncStatusProvider";
import { syncSettings, syncStatus } from "@/features/sync/sync-fixtures";
import { SettingsView } from "@/features/settings/SettingsView";
import { SearchPage } from "@/features/settings/pages/SearchPage";
import { SettingsStateContext } from "@/features/settings/use-settings-state";
import {
  SETTINGS_ENTRIES,
  sourceEntries,
} from "@/features/settings/settings-search";
import { findSetting } from "@/features/settings/settings-highlight";
import { SETTINGS_SECTIONS } from "@/features/settings/settings-sections";
import { agentSkillsClient } from "@/lib/api/agent-skills";
import { cliClient } from "@/lib/api/cli";
import { diagnosticsClient } from "@/lib/api/diagnostics";
import { sourcesClient } from "@/lib/api/sources";
import { workspaceClient } from "@/lib/api/workspace";
import { syncApi } from "@/lib/sync-api";
import { TestReads } from "@/lib/workspace-reads/testing";
import { githubSource, githubIntegration } from "@/test/source-fixtures";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn().mockImplementation(async (command: string) => {
    if (command === "get_github_repositories") {
      const integration = githubIntegration();
      return {
        id: integration.id,
        repositories: integration.repositories,
        project_sites_without_rules: integration.project_sites_without_rules,
        has_tracked_tickets: integration.has_tracked_tickets,
      };
    }
    if (command === "get_github_readiness") {
      const integration = githubIntegration();
      return {
        hosts: integration.hosts,
        migration_notices: integration.migration_notices,
      };
    }
    if (command === "workspace_instructions")
      return {
        active_guide_id: null,
        guides: [],
        trashed_guide: null,
        topics: [],
      };
    if (command === "attachment_upload_destination")
      return {
        kind: "google_drive",
        destination: {
          connection_id: "account",
          folder_id: "folder",
          resource_key: null,
        },
        folder_name: "Specs",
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
const agentBrowser = vi.hoisted(() => ({ available: true }));
vi.mock("@/lib/api/agent-browser-settings", () => ({
  agentBrowserSettingsClient: {
    listen: vi.fn(async () => () => {}),
    read: vi.fn(async () => ({
      available: agentBrowser.available,
      on: false,
      sites: [],
      program: {
        version: "160.0.0.0",
        size: 1,
        state: { state: "ready" },
      },
    })),
  },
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
vi.mock("@/lib/api/diagnostics", async (original) => {
  const actual = await original<typeof import("@/lib/api/diagnostics")>();
  return {
    ...actual,
    diagnosticsClient: {
      ...actual.diagnosticsClient,
      logLevel: vi.fn(),
      recentErrors: vi.fn(),
    },
  };
});
vi.mock("@/lib/api/sources", async (original) => ({
  ...(await original<typeof import("@/lib/api/sources")>()),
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
vi.mock("@/lib/sync-api", async (original) => ({
  ...(await original<typeof import("@/lib/sync-api")>()),
  syncApi: {
    status: vi.fn(),
    settings: vi.fn(),
    setSettings: vi.fn(),
    setupOptions: vi.fn(),
    devices: vi.fn(),
    flushOnExit: vi.fn(),
  },
}));

beforeEach(() => {
  vi.mocked(cliClient.check).mockResolvedValue({
    found: false,
    on_path: false,
    path: null,
    version: null,
    version_matches: null,
    workspace_path: null,
    workspace_matches: null,
    app_version: "0.1.0",
    app_workspace_path: "/w",
    suggested_directory: "~/.local/bin",
  });
  vi.mocked(agentSkillsClient.list).mockResolvedValue([]);
  vi.mocked(diagnosticsClient.logLevel).mockResolvedValue({
    level: "info",
    debug: false,
    env_override: null,
    report_started_at: null,
  });
  vi.mocked(diagnosticsClient.recentErrors).mockResolvedValue([]);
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
  vi.mocked(syncApi.status).mockResolvedValue(syncStatus());
  vi.mocked(syncApi.settings).mockResolvedValue(syncSettings());
  vi.mocked(syncApi.devices).mockResolvedValue([]);
  vi.spyOn(
    defaultQuickCaptureClient,
    "screenCapturePermission",
  ).mockResolvedValue({ supported: true, status: "unknown" });
});
afterEach(() => {
  cleanup();
  localStorage.clear();
  vi.restoreAllMocks();
});

/** Text as people read it: one case, one kind of quote, one run of spaces. */
const plain = (text: string) =>
  text
    .replace(/[‘’]/g, "'")
    .replace(/\s+/g, " ")
    .replace(/[.\s]+$/, "")
    .trim()
    .toLowerCase();

test("Search offers the agent's browser only where ticketd has one", async () => {
  const found = async () => {
    render(
      <SettingsStateContext.Provider
        value={{
          query: "chromium",
          setQuery: () => {},
          openPage: () => {},
          openSetting: () => {},
          needsSetup: {},
          refreshIndicators: () => {},
          browserSupported: true,
        }}
      >
        <TestReads>
          <SyncStatusProvider>
            <SearchPage />
          </SyncStatusProvider>
        </TestReads>
      </SettingsStateContext.Provider>,
    );
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 100));
    });
    const shown = screen.queryByText("Let agents use a browser") !== null;
    cleanup();
    return shown;
  };
  expect(await found()).toBe(true);
  agentBrowser.available = false;
  expect(await found()).toBe(false);
  agentBrowser.available = true;
});

test("Agents show harness names only in the agents list", async () => {
  const client = createMockChatClient({
    harnesses: [{ id: "antigravity", name: "Antigravity", status: "ready" }],
  });
  render(
    <ChatClientContext value={client}>
      <TestReads>
        <SyncStatusProvider>
          <SettingsView
            selected="agents"
            onSelect={() => {}}
            onRestore={async () => {}}
          />
        </SyncStatusProvider>
      </TestReads>
    </ChatClientContext>,
  );
  const harnessNames = /Claude Code|Codex|Antigravity/i;
  await screen.findByText("Ready");
  const checked = screen.getByRole("list", { name: "Chat apps" });
  expect(screen.getAllByText(harnessNames)).toEqual([
    within(checked).getByText("Antigravity"),
  ]);
});

test("every search entry's title and description are on the page it opens", async () => {
  const drifted: string[] = [];
  for (const section of SETTINGS_SECTIONS) {
    const { unmount, container } = render(
      <TestReads>
        <SyncStatusProvider>
          <SettingsView
            selected={section.id}
            onSelect={() => {}}
            onRestore={async () => {}}
          />
        </SyncStatusProvider>
      </TestReads>,
      { wrapper: RestorePointsProvider },
    );
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 100));
    });
    const page = plain(document.body.textContent ?? "");
    for (const entry of SETTINGS_ENTRIES.filter(
      (candidate) => candidate.section === section.id,
    )) {
      const target = findSetting(container, entry.title);
      // A setting shown under another live value (a stop on the Workspace sync rail)
      // identifies itself via `data-setting` instead of repeating its search title/copy.
      if (
        target &&
        plain(target.getAttribute("data-setting") ?? "") === plain(entry.title)
      )
        continue;
      if (!page.includes(plain(entry.title)))
        drifted.push(`${section.id}: title "${entry.title}"`);
      // Search opens the page and shows this element.
      // (A row that is the page itself, such as Command line, has no element
      // of its own: Search just opens the page.)
      if (plain(entry.title) !== plain(section.label) && !target)
        drifted.push(`${section.id}: title "${entry.title}" is no element`);
      if (!page.includes(plain(entry.description)))
        drifted.push(
          `${section.id}: "${entry.title}" description "${entry.description}"`,
        );
    }
    unmount();
  }
  expect(drifted).toEqual([]);
}, 30_000);

test("a source page carries the title and description of its search entries", async () => {
  vi.mocked(sourcesClient.list).mockResolvedValue([githubSource]);
  vi.mocked(sourcesClient.configurationSummary).mockResolvedValue([]);
  vi.mocked(sourcesClient.checkConnection).mockResolvedValue({
    account: "octo",
  });
  render(
    <TestReads>
      <SyncStatusProvider>
        <SettingsView
          selected="source-github"
          onSelect={() => {}}
          onRestore={async () => {}}
        />
      </SyncStatusProvider>
    </TestReads>,
  );
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 100));
  });
  const page = plain(document.body.textContent ?? "");
  for (const entry of sourceEntries("github", "GitHub").filter(
    (candidate) => candidate.section === "source-github",
  )) {
    expect(page, entry.title).toContain(plain(entry.title));
    expect(page, entry.description).toContain(plain(entry.description));
  }
}, 30_000);
