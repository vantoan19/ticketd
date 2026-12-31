// @vitest-environment jsdom
import { vi } from "vitest";

vi.mock(
  "@/lib/feature-availability",
  async () => (await import("./app-test-mocks")).graphAvailability,
);
vi.mock("@tauri-apps/api/core", async () => ({
  ...(await import("./app-test-mocks")).tauriCoreMock,
  Channel: class {
    onmessage: (payload: unknown) => void = () => {};
  },
}));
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

import {
  beaconIcon,
  beaconWireSource,
  githubIntegration,
  githubWireSource,
} from "@/test/source-fixtures";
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
import type { RefreshReport, WireSourceEntry } from "@/lib/api/sources";
import { workspaceClient } from "@/lib/api/workspace";
import { pluginFoldersClient } from "@/lib/api/plugin-folders";
import { showAnswersByFrame } from "@/lib/workspace-reads";
import { deferred } from "@/lib/workspace-reads/test-support";
import { bridgeDefault } from "@/test/bridge-defaults";
import { planFlowFixture } from "@/test/plan-work-fixture";
import {
  bridge,
  bulkTicket,
  counted,
  graphAvailability,
  setupWorkspaceGraph,
  openMenu,
  projectForRemote,
  setupAppTestLifecycle,
} from "./app-test-harness";

setupAppTestLifecycle();

async function renderReviewApp(handlers: Record<string, unknown>) {
  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    const value = handlers[command];
    if (typeof value === "function") return value(args);
    return (
      value ??
      bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1])
    );
  });
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient } = await import("@/features/chats/mock-client");
  render(
    <ChatClientContext value={createMockChatClient()}>
      <App />
    </ChatClientContext>,
  );
  await act(async () => {});
}

const reviewSource = {
  provider: "github",
  provider_name: "GitHub",
  place: "acme/api",
  number: "#98",
  status_choices: ["Todo", "In progress", "In review"],
  id: "98",
  locator: "acme/api#98",
  display: "acme/api#98",
  url: "https://github.com/acme/api/issues/98",
  origin: "imported",
  ownership: "external",
  state: { category: "open", name: "Open" },
  closure_unrecognized: false,
  last_refreshed_at: null,
  last_attempt_at: null,
  last_error: null,
  content_locked: true,
  status_locked: false,
  duplicate_target: null,
};

const reviewSourceEntry = {
  connector: {
    provider: "github",
    name: "GitHub",
    contract_version: 1,
    capabilities: ["discover", "fetch", "comments", "publish"],
    schema: { fields: [] },
  },
  saved: {
    provider: "github",
    config: { repositories: ["acme/api"] },
    account: "octo",
    saved_at: "2026-02-01T00:00:00Z",
  },
};

test("an archived Project's scope reflects reactivation even if the catalog refresh fails", async () => {
  let archived = true;
  const project = { id: "smoke", name: "Smoke project", path: "", paths: [] };
  const listProjects = vi.fn(() => {
    if (!archived) throw new Error("Project list unavailable");
    return [{ ...project, archived }];
  });
  await renderReviewApp({
    list_projects: listProjects,
    set_project_archived: (args: { id: string; archived: boolean }) => {
      expect(args.id).toBe(project.id);
      archived = args.archived;
      return { project: { ...project, archived }, change: "reactivated" };
    },
  });
  const scopes = within(
    await screen.findByRole("navigation", { name: "Project scopes" }),
  );
  expect(scopes.queryByRole("button", { name: project.name })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Projects" }));
  fireEvent.click(await screen.findByRole("radio", { name: "Archived" }));
  fireEvent.click(
    await screen.findByRole("button", {
      name: `Open tickets of ${project.name}`,
    }),
  );

  const list = within(
    await screen.findByRole("region", { name: project.name }),
  );
  expect(list.getByText("Archived")).toBeTruthy();
  expect(await list.findByText("No tickets in Smoke project")).toBeTruthy();
  expect(list.queryByRole("button", { name: "New ticket" })).toBeNull();
  fireEvent.click(list.getByRole("button", { name: "Reactivate" }));

  const restored = await scopes.findByRole("button", { name: project.name });
  expect(restored.getAttribute("aria-current")).toBe("page");
  expect(list.queryByText("Archived")).toBeNull();
  await waitFor(() =>
    expect(listProjects.mock.results.some(({ type }) => type === "throw")).toBe(
      true,
    ),
  );
  expect(document.activeElement).toBe(
    list.getByRole("button", { name: "Filters" }),
  );
});

test("Settings renders the registered providers' display data as text and an isolated icon", async () => {
  await renderReviewApp({
    list_sources: [githubWireSource, beaconWireSource],
    source_check_connection: () => {
      throw { code: "unauthenticated", message: "Signed out", fields: [] };
    },
    source_configuration_summary: [
      { text: "Imports issues for ", emphasis: false },
      { text: "PLATFORM", emphasis: true },
      { text: ".", emphasis: false },
    ],
  });

  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Ticket sources" }),
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "Open Beacon Tracker" }),
  );
  const heading = await screen.findByRole("heading", {
    name: "Beacon Tracker",
  });
  expect(
    await screen.findByText("Open Beacon Console and sign in."),
  ).toBeTruthy();
  expect(screen.getByText("Use a Beacon team key.")).toBeTruthy();
  expect(
    screen.getByText("Routine sync only reads from Beacon Tracker."),
  ).toBeTruthy();
  expect(screen.getByPlaceholderText("e.g. PLATFORM")).toHaveProperty(
    "value",
    "PLATFORM",
  );
  expect((await screen.findByTestId("source-readback")).textContent).toBe(
    "Imports issues for PLATFORM.",
  );
  const icon = heading.closest("header")?.querySelector("svg");
  expect(icon?.querySelector("image")?.getAttribute("href")).toBe(
    `data:image/svg+xml,${encodeURIComponent(beaconIcon)}`,
  );
  expect(icon?.querySelector("script")).toBeNull();
});

test("an external plugin approval refreshes the cached connector directory on return to Settings", async ({
  onTestFinished,
}) => {
  const token = vi.spyOn(bridge.token, "next").mockReturnValue(0);
  let requestFolder: ((folder: string) => void) | undefined;
  const listen = vi
    .spyOn(pluginFoldersClient, "listen")
    .mockImplementation(async (onRequest) => {
      requestFolder = onRequest;
      return () => {};
    });
  onTestFinished(() => {
    listen.mockRestore();
    token.mockRestore();
  });

  const path = "/fixtures/harbor";
  const connector = {
    id: "plugin:harbor:crm",
    name: "Harbor CRM",
    description: "Find customers",
    sign_in: "none_required",
    sign_in_fields: [],
    status: "disconnected",
    plugin_name: "harbor",
    server_name: "crm",
    plugin_display_name: "Harbor",
    host: "mcp.harbor.test",
    opens: "",
    reads: "",
    asks: "",
    uses_browser: false,
    account: null,
    last_used_at: null,
  };
  const installed = {
    folder: {
      name: "harbor",
      display_name: "Harbor",
      publisher: null,
      version: null,
      warnings: [],
      servers: [
        {
          name: "crm",
          type: "streamable-http",
          hosts: [connector.host],
          address: "https://mcp.harbor.test/team",
          sign_in: [],
          sign_in_fields: [],
          tools: {},
          tickets: null,
          program: null,
        },
      ],
    },
    origin: path,
    revision: "reviewed",
    approval_id: "reviewed@approval",
  };
  let approved = false;
  const listConnectors = vi.fn(() => (approved ? [connector] : []));
  await renderReviewApp({
    list_plugin_connectors: listConnectors,
    list_plugin_folders: () => (approved ? [installed] : []),
    plugin_folder_prepare: { ...installed, id: "review" },
    plugin_folder_approve: () => {
      approved = true;
      return installed;
    },
  });

  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  fireEvent.click(await screen.findByRole("button", { name: "Plugins" }));
  const cachedList = await screen.findByRole("list", { name: "Connectors" });
  expect(
    within(cachedList).queryByRole("button", { name: "Connect Harbor CRM" }),
  ).toBeNull();
  expect(listConnectors).toHaveBeenCalledOnce();
  fireEvent.click(screen.getByRole("button", { name: "Back to All tickets" }));
  await waitFor(() => expect(cachedList.isConnected).toBe(false));

  expect(requestFolder).toBeDefined();
  act(() => requestFolder?.(path));
  const review = await screen.findByRole("dialog", { name: "Add Harbor?" });
  fireEvent.click(within(review).getByRole("button", { name: "Add plugin" }));

  expect(
    await screen.findByRole(
      "button",
      { name: "Connect Harbor CRM" },
      { timeout: 4_000 },
    ),
  ).toBeTruthy();
});

test("entering Ticket sources checks the registry after an older startup read finishes", async ({
  onTestFinished,
}) => {
  const token = vi.spyOn(bridge.token, "next").mockReturnValue(0);
  onTestFinished(() => token.mockRestore());
  const startup = deferred<WireSourceEntry[]>();
  const afterEntry = deferred<WireSourceEntry[]>();
  const list = vi
    .fn(() => afterEntry.promise)
    .mockImplementationOnce(() => startup.promise);
  await renderReviewApp({ list_sources: list });
  await waitFor(() => expect(list).toHaveBeenCalledOnce());

  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Ticket sources" }),
  );
  await screen.findByRole("heading", { name: "Ticket sources" });
  expect(list).toHaveBeenCalledOnce();

  // The old read saw Beacon before a separate process removed the program.
  await act(async () => {
    startup.resolve([githubWireSource, { ...beaconWireSource, saved: null }]);
  });
  await waitFor(() => expect(list).toHaveBeenCalledTimes(2), { timeout: 1000 });
  expect(
    (
      screen.getByRole("button", {
        name: "Open Beacon Tracker",
      }) as HTMLButtonElement
    ).disabled,
  ).toBe(true);
  await act(async () => afterEntry.resolve([githubWireSource]));
  await screen.findByRole("button", { name: "Open GitHub" });
  expect(
    screen.queryByRole("button", { name: "Open Beacon Tracker" }),
  ).toBeNull();
  expect(list).toHaveBeenCalledTimes(2);
});

test("a failed catalog check keeps old source rows unavailable until retry confirms the current programs", async ({
  onTestFinished,
}) => {
  const token = vi.spyOn(bridge.token, "next").mockReturnValue(0);
  onTestFinished(() => token.mockRestore());
  const afterEntry = deferred<WireSourceEntry[]>();
  const initial = [githubWireSource, { ...beaconWireSource, saved: null }];
  let listed = initial;
  let unreadable = false;
  await renderReviewApp({
    list_sources: () => (unreadable ? afterEntry.promise : listed),
    source_check_connection: { account: "demo" },
  });

  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Ticket sources" }),
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "Open Beacon Tracker" }),
  );
  unreadable = true;
  fireEvent.click(
    await screen.findByRole("button", { name: "Back to Ticket sources" }),
  );
  await screen.findByRole("heading", { name: "Ticket sources" });
  const open = screen.getByRole("button", {
    name: "Open Beacon Tracker",
  }) as HTMLButtonElement;
  const staleRow = open.closest('[role="listitem"]')!;
  const add = screen.getByRole("button", {
    name: "Add a custom source",
  }) as HTMLButtonElement;
  expect(open.disabled).toBe(true);
  expect(add.disabled).toBe(true);
  open.focus();
  expect(document.activeElement).not.toBe(open);
  fireEvent.keyDown(open, { key: "Enter" });
  fireEvent.click(staleRow);
  fireEvent.click(open);
  fireEvent.click(add);
  expect(screen.getByRole("heading", { name: "Ticket sources" })).toBeTruthy();

  // A native frame may not have delivered the observer notification yet.
  const frame = vi.spyOn(window, "requestAnimationFrame").mockReturnValue(1);
  const stopFraming = showAnswersByFrame();
  try {
    await act(async () => afterEntry.reject(new Error("unreadable registry")));
    expect(screen.getByRole("alert").textContent).toContain(
      "Couldn't load ticket sources",
    );
    expect(screen.getByRole("button", { name: "Open Beacon Tracker" })).toBe(
      open,
    );
    expect(open.disabled).toBe(true);
    expect(add.disabled).toBe(true);
  } finally {
    stopFraming();
    frame.mockRestore();
  }
  const failure = screen.getByRole("alert");
  unreadable = false;
  listed = [githubWireSource];
  fireEvent.click(within(failure).getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(add.disabled).toBe(false));
  expect(
    screen.queryByRole("button", { name: "Open Beacon Tracker" }),
  ).toBeNull();

  const github = screen.getByRole<HTMLButtonElement>("button", {
    name: "Open GitHub",
  });
  expect(github.disabled).toBe(false);
  github.focus();
  expect(document.activeElement).toBe(github);
  fireEvent.click(github.closest('[role="listitem"]')!);
  await screen.findByRole("heading", { name: "GitHub", level: 1 });
});

test.for(["installed", "development", "project setup"])(
  "a %s first-save draft survives catalog removal and a competing connection",
  async (kind, { onTestFinished }) => {
    const development = kind === "development";
    const fromProject = kind === "project setup";
    const saveLabel = development ? "Save" : "Add connection";
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    let token = 0;
    const changes = vi
      .spyOn(bridge.token, "next")
      .mockImplementation(() => token);
    onTestFinished(() => changes.mockRestore());
    const project = { ...projectForRemote, remote: "github.com/acme/api" };
    const source = {
      ...beaconWireSource.saved!,
      id: "beacon",
      name: "Beacon Tracker",
    };
    const preview = {
      provider: "beacon",
      account: "demo",
      matched: 0,
      complete: true,
      issues: [],
    };
    const extension = {
      id: "beacon",
      version: "0.1.0",
      path: "/fixture/a",
      approval_revision: "a".repeat(64),
      development,
      hosts: [],
      command: "beacon",
      stopped: false,
      bundled: false,
    };
    const unsaved = {
      ...beaconWireSource,
      development,
      saved: null,
      next_id: "beacon",
      extension,
    };
    let catalog: WireSourceEntry[] = [githubWireSource, unsaved];
    let catalogRead: Promise<WireSourceEntry[]> | null = null;
    const list = vi.fn(() => catalogRead ?? catalog);
    const pick = vi
      .spyOn(workspaceClient, "chooseFolder")
      .mockResolvedValue("/fixture/b");
    onTestFinished(() => pick.mockRestore());
    const replacement = {
      ...unsaved,
      extension: {
        ...extension,
        version: "0.2.0",
        path: "/fixture/b",
        approval_revision: "b".repeat(64),
      },
    };
    const competing = { ...source, name: "Existing Beacon connection" };
    const replacementCatalog = [
      githubWireSource,
      { ...replacement, saved: competing, next_id: "beacon-2" },
    ];
    const firstSave = deferred<unknown>();
    const save = vi
      .fn<(args: unknown) => unknown>(() => ({
        source: { ...source, id: "beacon-2" },
        preview,
      }))
      .mockImplementationOnce(() => firstSave.promise);
    await renderReviewApp({
      list_sources: list,
      source_check_connection: { account: "demo" },
      source_preview: preview,
      add_source_connection: save,
      source_extension_prepare: {
        token: "approved-b",
        extension: replacement.extension,
        executable: "/fixture/b/beacon",
        saved_keys: [],
        args: [],
      },
      source_extension_add: () => {
        catalog = replacementCatalog;
        return replacement.extension;
      },
      ...(fromProject && {
        list_projects: [project],
        project_source_candidates: [
          {
            source: "beacon",
            provider: "beacon",
            connection_id: null,
            name: "Beacon Tracker",
          },
        ],
        preview_connect_source: {
          project_id: project.id,
          project_remote: project.remote,
          provider: "beacon",
          connection_id: null,
          repository: "acme/api",
          source: "not_connected",
          tickets: [],
          fingerprint: "setup",
        },
      }),
    });

    if (fromProject) {
      const sidebar = within(
        screen.getByRole("navigation", { name: "Project scopes" }),
      );
      fireEvent.click(await sidebar.findByRole("button", { name: "API repo" }));
      fireEvent.click(await screen.findByRole("button", { name: "Set up" }));
      fireEvent.click(
        await screen.findByRole("button", { name: "Set up Beacon Tracker" }),
      );
    } else {
      fireEvent.click(screen.getByRole("button", { name: "Settings" }));
      fireEvent.click(
        await screen.findByRole("button", { name: "Ticket sources" }),
      );
      await waitFor(() =>
        expect(
          (
            screen.getByRole("button", {
              name: "Open Beacon Tracker",
            }) as HTMLButtonElement
          ).disabled,
        ).toBe(false),
      );
      fireEvent.click(
        screen.getByRole("button", { name: "Open Beacon Tracker" }),
      );
      if (!development)
        fireEvent.click(
          await screen.findByRole("button", { name: "Add a connection" }),
        );
    }
    fireEvent.change(await screen.findByPlaceholderText("e.g. PLATFORM"), {
      target: { value: "PLATFORM" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Preview matches" }));
    await screen.findByRole("region", { name: "Preview" });
    fireEvent.click(screen.getByRole("button", { name: saveLabel }));
    await screen.findByRole("button", { name: "Saving…" });

    const publish = async (entries: WireSourceEntry[]) => {
      catalog = entries;
      token++;
      await act(async () => vi.advanceTimersByTimeAsync(2000));
      expect(list).toHaveLastReturnedWith(entries);
    };
    await publish([githubWireSource]);
    firstSave.reject({
      code: "extension_approval_retired",
      message: "approval retired",
    });
    await screen.findByText(
      /This source was removed or replaced/,
      {},
      { timeout: 1_000 },
    );
    expect(screen.getByPlaceholderText("e.g. PLATFORM")).toHaveProperty(
      "value",
      "PLATFORM",
    );
    expect(
      (
        screen.getByRole("button", {
          name: saveLabel,
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);

    if (kind === "installed") {
      fireEvent.click(screen.getByRole("button", { name: "Add again…" }));
      const consent = await screen.findByRole("dialog", {
        name: "Add Beacon as a ticket source?",
      });
      expect(consent.textContent).toContain("beacon 0.2.0");
      fireEvent.click(
        within(consent).getByRole("button", { name: "Add source" }),
      );
    } else {
      if (development) {
        const unavailable = deferred<WireSourceEntry[]>();
        catalogRead = unavailable.promise;
        fireEvent.click(
          screen.getByRole("button", { name: "Check for source" }),
        );
        await screen.findByRole("button", { name: "Checking for source…" });
        unavailable.reject(new Error("registry not readable"));
        await screen.findByText("Couldn't load ticket sources.");
      }
      catalogRead = null;
      catalog = replacementCatalog;
      fireEvent.click(
        screen.getByRole("button", {
          name: development ? "Retry" : "Check for source",
        }),
      );
    }
    await waitFor(() => expect(list).toHaveLastReturnedWith(catalog));
    expect(screen.getByPlaceholderText("e.g. PLATFORM")).toHaveProperty(
      "value",
      "PLATFORM",
    );
    const previewButton = screen.getByRole("button", {
      name: "Preview matches",
    }) as HTMLButtonElement;
    await waitFor(() => expect(previewButton.disabled).toBe(false));
    expect(
      (
        screen.getByRole("button", {
          name: saveLabel,
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);
    fireEvent.click(previewButton);
    await screen.findByRole("region", { name: "Preview" });
    catalog = [
      githubWireSource,
      { ...replacement, saved: competing, next_id: "beacon-2" },
      {
        ...replacement,
        saved: { ...source, id: "beacon-2" },
        next_id: "beacon-3",
      },
    ];
    fireEvent.click(screen.getByRole("button", { name: saveLabel }));
    if (!fromProject) await screen.findByText("Saved configuration");
    expect(save).toHaveBeenCalledTimes(2);
    expect(save).toHaveBeenNthCalledWith(
      1,
      expect.objectContaining({
        connection: "beacon",
        approvalRevision: extension.approval_revision,
      }),
    );
    expect(save).toHaveBeenNthCalledWith(
      2,
      expect.objectContaining({
        connection: "beacon-2",
        approvalRevision: replacement.extension.approval_revision,
      }),
    );
    const previews = bridge.invoke.mock.calls.filter(
      ([name]) => name === "source_preview",
    );
    expect(previews.map(([, args]) => args.approvalRevision)).toEqual([
      extension.approval_revision,
      replacement.extension.approval_revision,
    ]);
  },
);

test("returning to Ticket sources shows a saved connection as unavailable after its program is removed", async ({
  onTestFinished,
}) => {
  const token = vi.spyOn(bridge.token, "next").mockReturnValue(0);
  onTestFinished(() => token.mockRestore());
  const connection = {
    ...beaconWireSource,
    saved: { ...beaconWireSource.saved!, id: "beacon" },
  };
  let removed = false;
  const refresh = deferred<RefreshReport>();
  await renderReviewApp({
    list_sources: () => [
      githubWireSource,
      removed ? { ...connection, unavailable: true } : connection,
    ],
    source_check_connection: { account: "demo" },
    refresh_sources: () => refresh.promise,
  });

  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Ticket sources" }),
  );
  const before = await screen.findByRole("button", {
    name: "Open Beacon Tracker",
  });
  expect(
    within(before.closest<HTMLElement>('[role="listitem"]')!).getByText(
      "Connected",
    ),
  ).toBeTruthy();
  fireEvent.click(before);
  fireEvent.click(await screen.findByRole("button", { name: "Sync now" }));
  await screen.findByText("Syncing Beacon Tracker…");

  // The CLI changes the registry independently of the Workspace token.
  removed = true;
  refresh.resolve({
    imported: [],
    updated: [],
    unchanged: 0,
    failures: [
      {
        provider: "beacon",
        reference: null,
        scope: "source",
        code: "extension_approval_retired",
        message: "Beacon was removed while the sync ran",
      },
    ],
    refreshed_at: "2026-02-02T00:00:00Z",
  });
  await screen.findByText(/Changes from the old program were discarded/);
  fireEvent.click(
    screen.getByRole("button", { name: "Back to Ticket sources" }),
  );
  const after = await screen.findByRole("button", {
    name: "Open Beacon Tracker",
  });
  expect(
    await within(after.closest<HTMLElement>('[role="listitem"]')!).findByText(
      "Unavailable",
      {},
      { timeout: 1_000 },
    ),
  ).toBeTruthy();
  expect(screen.getByRole("button", { name: "Open GitHub" })).toBeTruthy();
});

test("a new connection can be configured while the shared source list is refreshing", async () => {
  const available = { ...beaconWireSource, saved: null, next_id: "beacon" };
  const source = {
    id: "beacon",
    name: "Work tracker",
    provider: "beacon",
    account: "demo",
    config: { team: "PLATFORM" },
    saved_at: "2026-02-01T00:00:00Z",
  };
  const preview = {
    provider: "beacon",
    account: "demo",
    matched: 0,
    complete: true,
    issues: [],
  };
  const readAfterSave = vi.fn(() => new Promise(() => {}));
  let saved = false;
  const addSource = vi.fn(() => {
    saved = true;
    return { source, preview };
  });
  await renderReviewApp({
    list_sources: () => (saved ? readAfterSave() : [available]),
    source_check_connection: { account: "demo" },
    source_preview: preview,
    add_source_connection: addSource,
  });

  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Ticket sources" }),
  );
  // A source with no connection yet is a row like any other; its page connects it.
  fireEvent.click(
    await screen.findByRole("button", { name: "Open Beacon Tracker" }),
  );
  fireEvent.change(screen.getByPlaceholderText("e.g. PLATFORM"), {
    target: { value: source.config.team },
  });
  fireEvent.click(screen.getByRole("button", { name: "Preview matches" }));
  await screen.findByText(/No open issues match these rules/);
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  await waitFor(() => expect(readAfterSave).toHaveBeenCalled());
  expect(addSource).toHaveBeenCalledWith({
    provider: "beacon",
    connection: "beacon",
    name: "Beacon Tracker",
    config: { team: "PLATFORM" },
  });
  expect(await screen.findByText("Saved configuration")).toBeTruthy();
});

test("a legacy project offers the detected remote in its header and lets you dismiss it", async () => {
  await renderReviewApp({
    list_projects: [projectForRemote],
    detect_project_remote: { suggested: "github.com/acme/api", candidates: [] },
  });
  const sidebar = within(
    screen.getByRole("navigation", { name: "Project scopes" }),
  );
  fireEvent.click(await sidebar.findByRole("button", { name: "API repo" }));
  await screen.findByText("Detected github.com/acme/api.");
  fireEvent.click(screen.getByRole("button", { name: "Set as remote?" }));
  const dialog = within(
    await screen.findByRole("dialog", { name: "Edit project" }),
  );
  expect(
    dialog.getByRole("textbox", { name: "Project remote" }),
  ).toHaveProperty("value", "github.com/acme/api");
  fireEvent.click(dialog.getByRole("button", { name: "Cancel" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Dismiss Project remote note" }),
  );
  expect(screen.queryByRole("button", { name: "Set as remote?" })).toBeNull();
});

test("setting up the source from a project pre-fills discovery and resumes backfill review after save", async () => {
  const project = { ...projectForRemote, remote: "github.com/acme/api" };
  const projectSite = {
    project: { id: project.id, name: project.name },
    host: "github.com",
    login: "project-bot",
  };
  let saved = false;
  let archived = false;
  const rule = { repository: project.remote, assignee: null, labels: [] };
  const available = githubIntegration();
  const configured = {
    ...available.repositories[0]!,
    ...rule,
    project: { id: project.id, name: project.name },
    project_login: projectSite.login,
  };
  const discovery = {
    provider: "github",
    account: "project-bot",
    matched: 1,
    complete: true,
    issues: [],
  };
  await renderReviewApp({
    list_projects: () => [{ ...project, archived }],
    list_sources: [githubWireSource],
    get_github_repositories: () => ({
      id: available.id,
      repositories: saved ? [configured] : [],
      project_sites_without_rules: saved ? [] : [projectSite],
      has_tracked_tickets: available.has_tracked_tickets,
    }),
    get_github_readiness: () => ({
      hosts: available.hosts,
      migration_notices: available.migration_notices,
    }),
    project_source_candidates: [
      {
        source: "github",
        provider: "github",
        connection_id: null,
        name: "GitHub",
      },
    ],
    preview_connect_source: () => ({
      project_id: project.id,
      project_remote: project.remote,
      provider: "github",
      connection_id: null,
      repository: "acme/api",
      source: saved ? "already_listed" : "add_repository",
      tickets: ["T-ABCDE"],
      fingerprint: saved ? "backfill" : "setup",
    }),
    source_options: [],
    preview_github_repository: discovery,
    save_github_repository: () => {
      saved = true;
      return configured;
    },
  });
  const sidebar = within(
    screen.getByRole("navigation", { name: "Project scopes" }),
  );
  fireEvent.click(await sidebar.findByRole("button", { name: "API repo" }));
  await screen.findByText("Issues from this repository aren't being imported.");
  fireEvent.click(screen.getByRole("button", { name: "Set up" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Add repository…" }),
  );
  const setup = within(
    await screen.findByRole("dialog", { name: "Add a repository" }),
  );
  expect(setup.getByText(project.remote)).toBeTruthy();
  const scope = setup.getByRole("group", { name: "Repository scope" });
  expect(scope.textContent).toContain(project.name);
  expect(scope.textContent).toContain("project-bot");
  const labels = setup.getByRole("textbox", { name: "Labels" });
  fireEvent.change(labels, { target: { value: "bug" } });
  await waitFor(() =>
    expect(bridge.invoke).toHaveBeenCalledWith("source_options", {
      provider: "github",
      field: "labels",
      query: "bug",
      config: {
        github_site: "github.com",
        repositories: ["acme/api"],
        account: "project-bot",
      },
    }),
  );
  fireEvent.change(labels, { target: { value: "" } });
  fireEvent.click(setup.getByRole("button", { name: "Preview matches" }));
  expect(
    (await setup.findByRole("region", { name: "Preview" })).textContent,
  ).toContain("Checked as project-bot");
  fireEvent.click(setup.getByRole("button", { name: "Add repository" }));
  const review = within(
    await screen.findByRole("dialog", { name: "Connect project to GitHub" }),
  );
  expect(await review.findByText("Link 1 existing ticket")).toBeTruthy();
  expect(review.queryByText(/Import issues from/)).toBeNull();
  expect(
    bridge.invoke.mock.calls.filter(
      ([command, args]) =>
        command === "preview_connect_source" && args?.projectId === project.id,
    ).length,
  ).toBeGreaterThan(1);
  expect(bridge.invoke).toHaveBeenCalledWith("preview_connect_source", {
    source: "github",
    projectId: project.id,
  });
  expect(bridge.invoke).toHaveBeenCalledWith("preview_github_repository", {
    rule,
  });
  expect(bridge.invoke).toHaveBeenCalledWith("save_github_repository", {
    rule,
  });
  expect(
    bridge.invoke.mock.calls.some(([command]) => command === "connect_source"),
  ).toBe(false);
  expect(
    sidebar
      .getByText(project.name)
      .closest("button")
      ?.getAttribute("aria-current"),
  ).toBe("page");

  archived = true;
  await screen.findByRole("button", { name: "All tickets", current: "page" });
  await waitFor(() =>
    expect(
      screen.queryByRole("dialog", { name: "Connect project to GitHub" }),
    ).toBeNull(),
  );
  fireEvent.click(screen.getByRole("button", { name: "Projects" }));
  fireEvent.click(await screen.findByRole("radio", { name: "Archived" }));
  fireEvent.click(
    await screen.findByRole("button", {
      name: `Open tickets of ${project.name}`,
    }),
  );
  await within(
    await screen.findByRole("region", { name: project.name }),
  ).findByRole("button", { name: "Reactivate" });

  archived = false;
  await sidebar.findByRole("button", { name: "API repo" });
  expect(
    screen.queryByRole("dialog", { name: "Connect project to GitHub" }),
  ).toBeNull();
});

test("a known ticket keeps its saved wrapped title and body while a fresh detail read is pending", async ({
  onTestFinished,
}) => {
  vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
  let workspaceToken = 1;
  const workspaceChanges = vi
    .spyOn(bridge.token, "next")
    .mockImplementation(() => workspaceToken);
  onTestFinished(() => {
    workspaceChanges.mockRestore();
  });
  const ticket = bulkTicket(1, {
    title:
      "A wrapped title from the existing list that needs several lines in a narrow document column",
    body: "The saved body remains readable while the detail read is pending.",
  });
  let holdRefresh = false;
  let resolveRefresh!: (value: typeof ticket) => void;
  const refresh = new Promise<typeof ticket>((resolve) => {
    resolveRefresh = resolve;
  });
  const refreshTicket = vi.fn(() => refresh);
  await renderReviewApp({
    find_tickets: [ticket],
    show_ticket: () => (holdRefresh ? refreshTicket() : ticket),
  });
  const row = () =>
    screen.getByRole("button", {
      name: /A wrapped title from the existing list/,
    });
  fireEvent.click(row());
  expect(await screen.findByText(ticket.body)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Close ticket details" }));

  holdRefresh = true;
  fireEvent.click(row());
  workspaceToken++;
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(refreshTicket).toHaveBeenCalled();
  const title = screen.getByRole("textbox", { name: "Title" });
  expect(title).toHaveProperty("value", ticket.title);
  expect(title).toHaveProperty("disabled", false);
  expect(screen.getByText(ticket.body)).toBeTruthy();
  const document = title.closest(".detail-content")!;
  expect(document.hasAttribute("inert")).toBe(false);
  const refreshed = {
    ...ticket,
    title: `${ticket.title} (updated)`,
    body: "The refreshed body replaces the saved copy.",
  };
  await act(async () => {
    resolveRefresh(refreshed);
  });
  await waitFor(() =>
    expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty(
      "value",
      refreshed.title,
    ),
  );
  expect(screen.getByText(refreshed.body)).toBeTruthy();
  expect(
    screen.getByRole("textbox", { name: "Title" }).closest(".detail-content"),
  ).toBe(document);
  expect(document.hasAttribute("inert")).toBe(false);
});

test("opening a trashed ticket shows its saved title and body while the detail read is pending", async () => {
  const ticketTitle =
    "A wrapped title from Trash that needs several lines in a narrow document column";
  const ticket = bulkTicket(1, {
    title: ticketTitle,
    body: "The archived body remains readable while the detail read is pending.",
    trashed: true,
  });
  let finishRead!: (value: typeof ticket) => void;
  const detail = new Promise<typeof ticket>((resolve) => {
    finishRead = resolve;
  });
  await renderReviewApp({
    list_trash: [ticket],
    show_ticket: () => detail,
  });
  fireEvent.click(screen.getByRole("button", { name: "Trash" }));
  fireEvent.click(await screen.findByRole("button", { name: /T-KQ1/ }));

  const title = screen.getByRole("heading", { name: ticketTitle });
  const document = title.closest(".detail-content")!;
  expect(document.hasAttribute("inert")).toBe(true);
  expect(screen.getByText(ticket.body)).toBeTruthy();
  expect(screen.queryByRole("textbox", { name: "Title" })).toBeNull();
  expect(
    screen.getByText("Loading the latest ticket. Showing its saved copy."),
  ).toBeTruthy();

  await act(async () => {
    finishRead(ticket);
  });
  await waitFor(() => expect(document.hasAttribute("inert")).toBe(false));
  expect(screen.getByRole("heading", { name: ticketTitle })).toBe(title);
  expect(screen.getByText(ticket.body)).toBeTruthy();
});

test("Source refresh and its persisted failure keep raw diagnostics behind Details", async () => {
  const raw = "RAW-SOURCE-TRANSPORT-0xdead";
  const ticket = bulkTicket(1, {
    source: {
      ...reviewSource,
      last_error: { code: "unavailable", message: raw },
    },
  });
  await renderReviewApp({
    find_tickets: [ticket],
    show_ticket: ticket,
    list_sources: [reviewSourceEntry],
    refresh_sources: {
      imported: [],
      updated: [],
      unchanged: 0,
      failures: [
        {
          provider: "github",
          reference: "T-KQ1",
          code: "unavailable",
          message: raw,
        },
      ],
      refreshed_at: "2026-02-02T00:00:00Z",
    },
  });
  fireEvent.click(screen.getByRole("button", { name: /T-KQ1.*First/ }));
  fireEvent.click(
    await screen.findByRole("button", {
      name: "Explain read-only description",
    }),
  );
  expect(screen.queryByText(raw)).toBeNull();
  fireEvent.click(
    within(screen.getByRole("dialog")).getByRole("button", { name: "Details" }),
  );
  expect(screen.getByText(raw)).toBeTruthy();
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  fireEvent.click(screen.getByRole("button", { name: "Refresh" }));
  await act(async () => {});
  const failure = screen.getByRole("alert");
  expect(failure.textContent).toContain("Saved content is unchanged");
  expect(failure.textContent).not.toContain(raw);
  fireEvent.click(within(failure).getByRole("button", { name: "Details" }));
  expect(screen.getByText(raw)).toBeTruthy();
});

test("Automation settings retain the known switch state while Details owns diagnostics", async () => {
  const raw = "RAW-AUTOMATION-SETTING-0xdead";
  await renderReviewApp({
    start_at_login: true,
    automation_list: [],
    set_start_at_login: () => {
      throw new Error(raw);
    },
  });
  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  fireEvent.click(
    within(
      await screen.findByRole("navigation", { name: "Settings sections" }),
    ).getByRole("button", { name: /^Automations/ }),
  );
  const toggle = await screen.findByRole("switch", {
    name: "Start ticketd when you sign in",
  });
  await waitFor(() => expect(toggle.getAttribute("aria-checked")).toBe("true"));
  fireEvent.click(toggle);
  await act(async () => {});
  // The refused change leaves the known state, and the raw text waits in Details.
  expect(toggle.getAttribute("aria-checked")).toBe("true");
  expect(screen.getByRole("alert").textContent).not.toContain(raw);
  fireEvent.click(screen.getByRole("button", { name: "Details" }));
  expect(screen.getByText(raw)).toBeTruthy();
});

test("a ticket run failure retains the run and retries its same action with raw text only in Details", async () => {
  let fail = true;
  const raw = "RAW-RUN-ACTION-0xdead";
  const ticket = bulkTicket(1);
  const run = {
    id: "run-review",
    automation_id: "automation-review",
    automation_name: "Review changes",
    status: "needs_attention",
    reason: "Review the outcome",
    needs_you: true,
    answer: null,
    automation_deleted: false,
    ticket: { id: "1", reference: "T-KQ1", title: "First" },
    created_at: "2026-11-16T00:00:00Z",
  };
  await renderReviewApp({
    find_tickets: [ticket],
    show_ticket: ticket,
    automation_run_list_for_ticket: [run],
    automation_run_dismiss: () => {
      if (fail) throw new Error(raw);
      return null;
    },
  });
  fireEvent.click(screen.getByRole("button", { name: /T-KQ1.*First/ }));
  fireEvent.click(await screen.findByRole("button", { name: "Dismiss" }));
  await act(async () => {});
  const alert = screen.getByRole("alert");
  expect(alert.textContent).not.toContain(raw);
  fireEvent.click(within(alert).getByRole("button", { name: "Details" }));
  expect(screen.getByText(raw)).toBeTruthy();
  fail = false;
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await act(async () => {});
  expect(
    bridge.invoke.mock.calls
      .filter(([cmd]) => cmd === "automation_run_dismiss")
      .map(([, args]) => args),
  ).toEqual([{ id: "run-review" }, { id: "run-review" }]);
  expect(screen.queryByRole("alert")).toBeNull();
});

test("an unconfirmed publication hides diagnostics and prevents a blind second publish", async () => {
  const raw = "RAW-PUBLICATION-TRANSPORT-0xdead";
  const ticket = bulkTicket(1);
  await renderReviewApp({
    find_tickets: [ticket],
    show_ticket: ticket,
    list_sources: [reviewSourceEntry],
    preview_publication: {
      reference: "T-KQ1",
      provider: "github",
      provider_name: "GitHub",
      destination: "acme/api",
      destinations: ["acme/api"],
      title: "First",
      body: "",
      fingerprint: "00000000000000a1",
      eligibility: { kind: "eligible" },
      attempt: null,
    },
    publish_ticket: () => {
      throw { code: "publication_unresolved", message: raw };
    },
  });
  fireEvent.click(screen.getByRole("button", { name: /T-KQ1.*First/ }));
  await screen.findByRole("textbox", { name: "Title" });
  await screen.findByRole("button", { name: "Ticket actions" });
  openMenu("Ticket actions");
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Publish to GitHub…" }),
  );
  const dialog = await screen.findByRole("dialog", {
    name: "Publish T-KQ1 to GitHub",
  });
  fireEvent.click(
    await within(dialog).findByRole("button", { name: "Publish issue" }),
  );
  await act(async () => {});
  const failure = within(dialog).getByRole("alert");
  expect(failure.textContent).toContain("The issue may already exist");
  expect(failure.textContent).not.toContain(raw);
  expect(
    within(dialog).getByRole("button", { name: "Publish issue" }),
  ).toHaveProperty("disabled", true);
  expect(within(dialog).queryByRole("button", { name: "Retry" })).toBeNull();
  fireEvent.click(within(failure).getByRole("button", { name: "Details" }));
  expect(screen.getByText(raw)).toBeTruthy();
  expect(
    bridge.invoke.mock.calls.filter(([cmd]) => cmd === "publish_ticket"),
  ).toHaveLength(1);
});

test("a small Plan reaches a matching member after 250 workspace matches without an unbounded initial read", async () => {
  graphAvailability.workspaceGraphEnabled = true;
  const plan = {
    id: "late-match-plan",
    name: "Late match Plan",
    archived: false,
  };
  const member = bulkTicket(301, { title: "Needle member", plan_id: plan.id });
  const flow = planFlowFixture([member], [[member.reference], [], []]);
  const matches = Array.from({ length: 301 }, (_, index) => ({
    id: index === 300 ? member.id : `outside-match-${index}`,
    kind: "ticket",
    label:
      index === 300 ? "T-KQ301 · Needle member" : `Needle outside ${index}`,
    state: "Todo",
    trashed: false,
    activity_detail: false,
  }));
  let searches = 0;
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans") return [plan];
      if (command === "find_tickets") return [member];
      if (command === "plan_flow") return flow;
      if (command === "show_plan")
        return {
          plan,
          members: [member],
          documents: [],
          counts: counted({ todo: 1 }),
        };
      if (command === "workspace_graph") {
        const r = args.request as {
          search: string | null;
          hydrate_only: boolean;
          visible_ids: string[];
          cursor: string | null;
        };
        const offset = Number(r.cursor ?? 0);
        if (r.search && !r.hydrate_only) searches++;
        return {
          nodes: r.hydrate_only
            ? matches.filter((n) => r.visible_ids.includes(n.id))
            : matches.slice(offset, offset + 50),
          edges: [],
          node_tags: {},
          total: 301,
          omitted: false,
          omitted_groups: [],
          next_cursor:
            !r.hydrate_only && offset + 50 < matches.length
              ? String(offset + 50)
              : null,
        };
      }
      return bridgeDefault(command, args);
    },
  );
  // Paging is the only change in this test. Keep idle polls from replaying the search.
  const token = vi.spyOn(bridge.token, "next").mockReturnValue(0);
  try {
    render(<App />);
    fireEvent.click(
      await screen.findByRole("button", { name: /^Late match Plan/ }),
    );
    fireEvent.click(screen.getByRole("radio", { name: "Flow" }));
    const card = await screen.findByRole("button", {
      name: "T-KQ301 Needle member",
    });
    card.focus();
    fireEvent.keyDown(card, { key: "G", shiftKey: true });
    const graph = await screen.findByRole("region", {
      name: "Workspace graph",
    });
    await within(graph).findByText("1 ticket, 0 Documents");
    fireEvent.click(within(graph).getByRole("button", { name: "Filter" }));
    fireEvent.change(screen.getByLabelText("Search"), {
      target: { value: "Needle" },
    });
    await within(graph).findByText(
      /Some matching items are outside this search window/,
    );
    expect(searches).toBeLessThanOrEqual(5);
    fireEvent.click(within(graph).getByRole("button", { name: "Filter" }));
    fireEvent.click(within(graph).getByRole("button", { name: "Load more" }));
    await within(graph).findByText("1 ticket, 0 Documents");
    expect(graph.querySelector('[data-id="301"]')).toBeTruthy();
    fireEvent.click(within(graph).getByRole("radio", { name: "List" }));
    expect(
      within(graph).getByRole("button", { name: "T-KQ301 · Needle member" }),
    ).toBeTruthy();
    expect(searches).toBe(7);
    expect(
      within(graph).queryByRole("button", { name: "Load more" }),
    ).toBeNull();
  } finally {
    token.mockRestore();
  }
});

test.each(["Plan", "Workspace"])(
  "%s graph refresh retains its later window, filter, selection and next continuation",
  async (scope) => {
    const openWorkspaceGraph = setupWorkspaceGraph();
    const plan = {
      id: "revision-window",
      name: "Revision window",
      archived: false,
    };
    const members = Array.from({ length: 260 }, (_, index) =>
      bulkTicket(index + 1, {
        title: `Window member ${index + 1}`,
        plan_id: plan.id,
      }),
    );
    const flow = planFlowFixture(members, [
      members.map((ticket) => ticket.reference),
      [],
      [],
    ]);
    const nodes = members.map((ticket) => ({
      id: ticket.id,
      kind: "ticket",
      label: `${ticket.reference} · ${ticket.title}`,
      state: "Todo",
      trashed: false,
      activity_detail: false,
    }));
    let version = 0;
    const tokenBefore = bridge.token.next;
    bridge.token.next = () => version;
    let hydrates = 0;
    bridge.invoke.mockImplementation(
      (command: string, args: Record<string, unknown>) => {
        if (command === "list_plans") return [plan];
        if (command === "plan_flow") return flow;
        if (command === "find_tickets") {
          const f = args.filter as { offset: number; limit: number };
          return members.slice(f.offset, f.offset + f.limit);
        }
        if (command === "show_plan") {
          return {
            plan,
            members: args.includeMembers === false ? [] : members,
            documents: [],
            counts: counted({ todo: members.length }),
          };
        }
        if (command === "workspace_graph") {
          const r = args.request as {
            hydrate_only: boolean;
            visible_ids: string[];
            cursor: string | null;
          };
          if (r.hydrate_only) hydrates++;
          return {
            nodes: r.hydrate_only
              ? nodes.filter((n) => r.visible_ids.includes(n.id))
              : scope === "Workspace"
                ? nodes.slice(Number(r.cursor ?? 0), Number(r.cursor ?? 0) + 50)
                : [],
            edges: [],
            total: 260,
            node_tags: {},
            omitted: false,
            omitted_groups: [],
            next_cursor:
              !r.hydrate_only &&
              scope === "Workspace" &&
              Number(r.cursor ?? 0) + 50 < nodes.length
                ? String(Number(r.cursor ?? 0) + 50)
                : null,
          };
        }
        return bridgeDefault(command, args);
      },
    );
    try {
      render(<App />);
      if (scope === "Plan") {
        fireEvent.click(
          await screen.findByRole("button", { name: /^Revision window/ }),
        );
        fireEvent.click(screen.getByRole("radio", { name: "Flow" }));
        // Flow draws no link of its own: ⇧G on a card opens the Plan's part of
        // the Workspace graph, as the command palette's row does.
        fireEvent.keyDown(
          await screen.findByRole("button", {
            name: "T-KQ1 Window member 1",
          }),
          { key: "G", shiftKey: true },
        );
      } else await openWorkspaceGraph();
      const graph = await screen.findByRole("region", {
        name: "Workspace graph",
      });
      await within(graph).findByText("119 tickets, 0 Documents");
      fireEvent.click(within(graph).getByRole("button", { name: "Filter" }));
      fireEvent.keyDown(screen.getByRole("combobox", { name: "Type: All" }), {
        key: "Enter",
      });
      fireEvent.click(await screen.findByRole("option", { name: "Tickets" }));
      fireEvent.click(within(graph).getByRole("button", { name: "Filter" }));
      await act(async () => {});

      fireEvent.click(within(graph).getByRole("button", { name: "Load more" }));
      await waitFor(() =>
        expect(graph.querySelector('[data-id="120"]')).toBeTruthy(),
      );
      fireEvent.click(within(graph).getByRole("radio", { name: "List" }));
      const row = within(graph).getByRole("button", {
        name: "T-KQ120 · Window member 120",
      });
      fireEvent.click(row);
      row.focus();
      const before = [
        ...graph.querySelectorAll(".cgraph-scroll .cgraph-rows > li"),
      ].map((n) => n.textContent);
      const hydratesBefore = hydrates;
      version++;
      await vi.waitFor(() => expect(hydrates).toBeGreaterThan(hydratesBefore), {
        timeout: 10_000,
      });
      await act(async () => {});
      expect(
        [...graph.querySelectorAll(".cgraph-scroll .cgraph-rows > li")].map(
          (n) => n.textContent,
        ),
      ).toEqual(before);
      expect(
        within(graph).getByRole("button", {
          name: "T-KQ120 · Window member 120",
        }),
      ).toBe(row);
      expect(document.activeElement).toBe(row);
      expect(
        within(graph).getByRole("button", { name: "Center here" }),
      ).toBeTruthy();
      fireEvent.click(within(graph).getByRole("button", { name: "Load more" }));
      await within(graph).findByRole("button", {
        name: "T-KQ239 · Window member 239",
      });
      expect(
        within(graph).getByRole("button", {
          name: "T-KQ260 · Window member 260",
        }),
      ).toBeTruthy();
      if (scope === "Workspace") {
        expect(
          within(graph).getByRole("button", {
            name: "T-KQ1 · Window member 1",
          }),
        ).toBeTruthy();
      } else {
        expect(
          within(graph).queryByRole("button", {
            name: "T-KQ1 · Window member 1",
          }),
        ).toBeNull();
      }
    } finally {
      bridge.token.next = tokenBefore;
    }
  },
);

test.each(["confirmed", "lost reply"])(
  "publication %s keeps a failed read recoverable without sending another issue",
  async (outcome) => {
    const ticket = bulkTicket(1);
    const raw = "RAW-PUBLISH-READ-OR-REPLY";
    let published = false;
    let failRead = true;
    let writes = 0;
    const attempt = {
      id: "publication-followup",
      reference: "T-KQ1",
      provider: "github",
      destination: "acme/api",
      title: "First",
      body: "",
      state: "succeeded",
      started_at: "2026-11-16T00:00:00Z",
      updated_at: "2026-11-16T00:00:00Z",
      failure: null,
      issue: null,
    };
    await renderReviewApp({
      find_tickets: [ticket],
      list_sources: [reviewSourceEntry],
      show_ticket: () => {
        if (published && failRead) throw new Error(raw);
        return ticket;
      },
      preview_publication: {
        reference: "T-KQ1",
        provider: "github",
        provider_name: "GitHub",
        destination: "acme/api",
        destinations: ["acme/api"],
        title: "First",
        body: "",
        fingerprint: "00000000000000a1",
        eligibility: { kind: "eligible" },
        attempt: null,
      },
      publish_ticket: () => {
        writes++;
        published = true;
        if (outcome === "lost reply") throw new Error(raw);
        return { attempt, replayed: false };
      },
    });
    fireEvent.click(screen.getByRole("button", { name: /T-KQ1.*First/ }));
    await screen.findByRole("button", { name: "Ticket actions" });
    openMenu("Ticket actions");
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "Publish to GitHub…" }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "Publish T-KQ1 to GitHub",
    });
    fireEvent.click(
      await within(dialog).findByRole("button", { name: "Publish issue" }),
    );
    await act(async () => {});
    expect(
      within(dialog)
        .queryByRole("button", { name: "Publish issue" })
        ?.hasAttribute("disabled") ?? true,
    ).toBe(true);
    expect(
      within(dialog).getByText(
        outcome === "confirmed"
          ? "Publication confirmed."
          : "The outcome is not known.",
      ),
    ).toBeTruthy();
    const check = within(dialog).getByRole("button", {
      name: "Check saved state",
    });
    fireEvent.click(check);
    await act(async () => {});
    const alerts = within(dialog).getAllByRole("alert");
    expect(alerts.every((a) => !a.textContent?.includes(raw))).toBe(true);
    fireEvent.click(
      within(dialog).getAllByRole("button", { name: "Details" })[0]!,
    );
    expect(screen.getByText(raw)).toBeTruthy();
    expect(writes).toBe(1);
    fireEvent.keyDown(screen.getByText(raw), { key: "Escape" });
    failRead = false;
    fireEvent.click(check);
    await waitFor(() =>
      expect(
        screen.queryByRole("dialog", { name: "Publish T-KQ1 to GitHub" }),
      ).toBeNull(),
    );
    expect(writes).toBe(1);
  },
);

test("Run again remains blocked through pending and failed authoritative reads after a lost reply", async () => {
  const ticket = bulkTicket(1);
  const run = {
    id: "uncertain-run",
    automation_id: "review",
    automation_name: "Review",
    status: "needs_attention",
    reason: "Review outcome",
    needs_you: true,
    answer: null,
    automation_deleted: false,
    ticket: { id: "1", reference: "T-KQ1", title: "First" },
    created_at: "2026-11-16T00:00:00Z",
  };
  let writes = 0;
  let rejectRead: ((reason: unknown) => void) | undefined;
  let reconcile = false;
  await renderReviewApp({
    find_tickets: [ticket],
    show_ticket: ticket,
    automation_run_list_for_ticket: () => {
      if (!writes) return [run];
      if (reconcile) return [{ ...run, needs_you: false }];
      return new Promise((_resolve, reject) => {
        rejectRead = reject;
      });
    },
    automation_run_again: () => {
      writes++;
      throw new Error("RAW-LOST-RUN-REPLY");
    },
  });
  fireEvent.click(await screen.findByRole("button", { name: /T-KQ1.*First/ }));
  const again = await screen.findByRole("button", { name: "Run again" });
  fireEvent.click(again);
  await waitFor(() => expect(rejectRead).toBeTypeOf("function"));
  expect(again).toHaveProperty("disabled", true);
  fireEvent.click(again);
  expect(writes).toBe(1);
  await act(async () => {
    rejectRead!(new Error("RAW-RUN-READ-FAILURE"));
  });
  expect(again).toHaveProperty("disabled", true);
  expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
  const check = screen.getByRole("button", { name: "Check saved runs" });
  expect(
    screen.getAllByRole("alert").every((a) => !a.textContent?.includes("RAW-")),
  ).toBe(true);
  reconcile = true;
  fireEvent.click(check);
  await waitFor(() =>
    expect(screen.queryByRole("button", { name: "Run again" })).toBeNull(),
  );
  expect(writes).toBe(1);
});

test.each(["old first", "new first", "new focus"])(
  "Document Trash restore handles %s deferred reads without losing or stealing focus",
  async (order) => {
    const rows = [
      { id: "trash-alpha", heading: "Alpha" },
      { id: "trash-beta", heading: "Beta" },
    ];
    const tokenBefore = bridge.token.next;
    let version = 0;
    bridge.token.next = () => version;
    let reads = 0;
    let resolveOld: ((rows: unknown) => void) | undefined;
    let resolveNew: ((rows: unknown) => void) | undefined;
    bridge.invoke.mockImplementation((command: string, args) => {
      if (command === "trashed_documents") {
        reads++;
        if (reads === 1) return rows;
        return new Promise((resolve) => {
          if (reads === 2) resolveOld = resolve;
          else resolveNew = resolve;
        });
      }
      if (command === "set_document_trashed")
        return {
          id: "trash-alpha",
          title: "Alpha",
          body: "",
          trashed: false,
          created_at: "now",
          updated_at: "now",
        };
      return bridgeDefault(command, args);
    });
    try {
      const user = userEvent.setup();
      render(<App />);
      const nav = await screen.findByRole("button", { name: "Documents" });
      await user.click(nav);
      await user.click(await screen.findByRole("button", { name: /^Display/ }));
      await user.click(await screen.findByRole("menuitem", { name: /^Trash/ }));
      await screen.findByRole("button", { name: "Restore Alpha" });
      version++;
      await vi.waitFor(() => expect(resolveOld).toBeTypeOf("function"), {
        timeout: 4000,
      });
      await user.click(screen.getByRole("button", { name: "Restore Alpha" }));
      await waitFor(() => expect(resolveNew).toBeTypeOf("function"));
      if (order === "new focus") nav.focus();
      if (order === "new first") {
        await act(async () => {
          resolveNew!([rows[1]]);
        });
        await act(async () => {
          resolveOld!(rows);
        });
      } else {
        await act(async () => {
          resolveOld!(rows);
        });
        await act(async () => {
          resolveNew!([rows[1]]);
        });
      }
      expect(
        screen.queryByRole("button", { name: "Restore Alpha" }),
      ).toBeNull();
      expect(document.activeElement).toBe(
        order === "new focus"
          ? nav
          : screen.getByRole("button", { name: "Restore Beta" }),
      );
    } finally {
      bridge.token.next = tokenBefore;
    }
  },
);

test("many Plan filter windows retain bounded reads, full counts and identical Graph and List identities", async ({
  onTestFinished,
}) => {
  const previousToken = bridge.token.next;
  bridge.token.next = () => 0;
  onTestFinished(() => {
    bridge.token.next = previousToken;
  });
  const openWorkspaceGraph = setupWorkspaceGraph();
  const plans = Array.from({ length: 12 }, (_, index) => ({
    id: `late-plan-${index}`,
    name: `Late Plan ${index}`,
    archived: false,
  }));
  const members = plans.map((plan, index) =>
    bulkTicket(index + 1, {
      title: `Needle member ${index}`,
      plan_id: plan.id,
    }),
  );
  const all = [
    ...Array.from({ length: 250 }, (_, index) => ({
      id: `outside-${index}`,
      kind: "document",
      label: `Needle outside ${index}`,
      state: null,
      trashed: false,
      activity_detail: false,
    })),
    ...members.map((ticket) => ({
      id: ticket.id,
      kind: "ticket",
      label: `${ticket.reference} · ${ticket.title}`,
      state: "Todo",
      trashed: false,
      activity_detail: false,
    })),
  ];
  let planReads = 0;
  let filterReads = 0;
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans")
        return args.limit === undefined
          ? plans
          : plans.slice(
              Number(args.offset),
              Number(args.offset) + Number(args.limit),
            );
      if (command === "show_plan") {
        planReads++;
        return {
          plan: plans.find((p) => p.id === args.id),
          members: [],
          documents: [],
          counts: counted({ todo: 1 }),
        };
      }
      if (command === "find_tickets") {
        const f = args.filter as {
          plan: string | null;
          offset: number;
          limit: number;
        };
        return (
          f.plan ? members.filter((t) => t.plan_id === f.plan) : members
        ).slice(f.offset, f.offset + f.limit);
      }
      if (command === "workspace_graph") {
        const r = args.request as {
          search: string | null;
          hydrate_only: boolean;
          cursor: string | null;
          visible_ids: string[];
        };
        const offset = Number(r.cursor ?? 0);
        if (r.search && !r.hydrate_only) filterReads++;
        return {
          nodes: r.hydrate_only
            ? all.filter((n) => r.visible_ids.includes(n.id))
            : all.slice(offset, offset + 50),
          edges: [],
          node_tags: {},
          total: 262,
          omitted: false,
          omitted_groups: [],
          next_cursor:
            !r.hydrate_only && offset + 50 < all.length
              ? String(offset + 50)
              : null,
        };
      }
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  await openWorkspaceGraph();
  const graph = await screen.findByRole("region", { name: "Workspace graph" });
  await within(graph).findByText("Late Plan 7");
  planReads = 0;
  fireEvent.click(within(graph).getByRole("button", { name: "Filter" }));
  fireEvent.change(screen.getByLabelText("Search"), {
    target: { value: "Needle" },
  });
  await within(graph).findByText(
    /Some matching items are outside this search window/,
  );
  expect(planReads).toBeLessThanOrEqual(8);
  expect(filterReads).toBeLessThanOrEqual(6);
  fireEvent.click(within(graph).getByRole("button", { name: "Filter" }));
  fireEvent.click(within(graph).getByRole("button", { name: "Load more" }));
  await within(graph).findByText("Late Plan 7");
  await waitFor(() =>
    expect(graph.querySelector('[data-id="8"]')).toBeTruthy(),
  );
  expect(within(graph).getAllByText("1 ticket, 0 Documents")).toHaveLength(8);
  const drawn = [
    ...graph.querySelectorAll(".react-flow__node-card[data-id]"),
  ].map((n) => n.getAttribute("data-id"));
  fireEvent.click(within(graph).getByRole("radio", { name: "List" }));
  expect(
    graph.querySelectorAll(".cgraph-scroll .cgraph-rows > li"),
  ).toHaveLength(drawn.length);
  for (let index = 0; index < 8; index++)
    expect(
      within(graph).getByRole("button", {
        name: `T-KQ${index + 1} · Needle member ${index}`,
      }),
    ).toBeTruthy();
  // Finish this filter window, advance to the remaining Plans, then continue
  // their filter window. No omitted island is stranded behind a discarded cursor.
  fireEvent.click(within(graph).getByRole("button", { name: "Load more" }));
  await waitFor(() => expect(planReads).toBeGreaterThanOrEqual(20));
  fireEvent.click(within(graph).getByRole("button", { name: "Load more" }));
  await within(graph).findByRole("button", {
    name: "T-KQ12 · Needle member 11",
  });
});

test.each([false, true])(
  "a saturated Workspace island keeps every candidate reachable with an opaque next page (%s)",
  async (hasNextPage) => {
    const openWorkspaceGraph = setupWorkspaceGraph();
    const plan = {
      id: "saturated-plan",
      name: "Saturated island",
      archived: false,
    };
    const members = Array.from({ length: 119 }, (_, index) =>
      bulkTicket(index + 1, {
        title: `Island member ${index + 1}`,
        plan_id: plan.id,
      }),
    );
    const documents = Array.from({ length: 119 }, (_, index) => ({
      id: `island-doc-${index}`,
      heading: `Island Document ${index}`,
      trashed: false,
    }));
    const islandNodes = [
      ...members.map((t) => ({
        id: t.id,
        kind: "ticket",
        label: `${t.reference} · ${t.title}`,
        state: "Todo",
        trashed: false,
        activity_detail: false,
      })),
      ...documents.map((d) => ({
        id: d.id,
        kind: "document",
        label: d.heading,
        state: null,
        trashed: false,
        activity_detail: false,
      })),
    ];
    const outside = Array.from(
      { length: hasNextPage ? 90 : 40 },
      (_, index) => ({
        id: `candidate-${index}`,
        kind: "document",
        label: `Outside Document ${index}`,
        state: null,
        trashed: false,
        activity_detail: false,
      }),
    );
    // Ten current members precede distinct candidates; raw-page positions cannot
    // be counted from just the identities newly inserted into the drawing.
    const firstPage = [...islandNodes.slice(0, 10), ...outside.slice(0, 40)];
    const all = [...islandNodes, ...outside];
    let reads = 0;
    let hydrates = 0;
    let version = 0;
    const tokenBefore = bridge.token.next;
    bridge.token.next = () => version;
    const candidateCursors: (string | null)[] = [];
    bridge.invoke.mockImplementation(
      (command: string, args: Record<string, unknown>) => {
        if (command === "list_plans")
          return args.limit === undefined || Number(args.offset) === 0
            ? [plan]
            : [];
        if (command === "show_plan") {
          reads++;
          return {
            plan,
            members: [],
            documents,
            counts: counted({ todo: 119 }),
          };
        }
        if (command === "find_tickets") {
          const f = args.filter as {
            offset: number;
            limit: number;
            plan: string | null;
          };
          return f.plan ? members.slice(f.offset, f.offset + f.limit) : [];
        }
        if (command === "workspace_graph") {
          const r = args.request as {
            hydrate_only: boolean;
            visible_ids: string[];
            cursor: string | null;
          };
          if (r.hydrate_only) hydrates++;
          else candidateCursors.push(r.cursor);
          return {
            nodes: r.hydrate_only
              ? all.filter((n) => r.visible_ids.includes(n.id))
              : r.cursor === "opaque|next:page%"
                ? outside.slice(40)
                : firstPage,
            edges: [],
            node_tags: {},
            total: hasNextPage ? 329 : 279,
            omitted: false,
            omitted_groups: [],
            next_cursor:
              !r.hydrate_only && hasNextPage && r.cursor === null
                ? "opaque|next:page%"
                : null,
          };
        }
        return bridgeDefault(command, args);
      },
    );
    try {
      render(<App />);
      await openWorkspaceGraph();
      const graph = await screen.findByRole("region", {
        name: "Workspace graph",
      });
      await within(graph).findByText("119 tickets, 119 Documents");
      expect(graph.textContent).toContain("250 items");
      const reached = new Set<string>();
      const allReached = new Set<string>();
      for (let page = 0; page < 6; page++) {
        const drawn = [...graph.querySelectorAll(".react-flow__node[data-id]")]
          .map((n) => n.getAttribute("data-id")!)
          .filter((id) => id === plan.id || all.some((n) => n.id === id));
        fireEvent.click(within(graph).getByRole("radio", { name: "List" }));
        const rows = [
          ...graph.querySelectorAll(".cgraph-scroll .cgraph-rows > li"),
        ];
        expect(rows).toHaveLength(drawn.length);
        drawn.forEach((id) => allReached.add(id));
        const visibleCandidates = outside.filter(({ id }) =>
          drawn.includes(id),
        );
        const candidateRows = within(graph).queryAllByRole("button", {
          name: /^Outside Document /,
        });
        expect(
          candidateRows.map((row) => row.getAttribute("aria-label")).sort(),
        ).toEqual(visibleCandidates.map(({ label }) => label).sort());
        visibleCandidates.forEach(({ id }) => reached.add(id));
        if (page === 1) {
          const row = within(graph).getByRole("button", {
            name: "Outside Document 11",
          });
          fireEvent.click(row);
          row.focus();
          const before = rows.map((r) => r.textContent);
          const previousHydrates = hydrates;
          version++;
          await vi.waitFor(
            () => expect(hydrates).toBeGreaterThan(previousHydrates),
            {
              timeout: 4000,
            },
          );
          await act(async () => {});
          expect(
            [...graph.querySelectorAll(".cgraph-scroll .cgraph-rows > li")].map(
              (r) => r.textContent,
            ),
          ).toEqual(before);
          expect(document.activeElement).toBe(row);
        }
        const more = within(graph).queryByRole("button", { name: "Load more" });
        if (!more) break;
        fireEvent.click(within(graph).getByRole("radio", { name: "Graph" }));
        fireEvent.click(
          within(graph).getByRole("button", { name: "Load more" }),
        );
        await act(async () => {});
      }
      expect(reached.size).toBe(hasNextPage ? 90 : 40);
      expect(allReached.size).toBe(hasNextPage ? 329 : 279);
      expect(
        within(graph).queryByRole("button", { name: "Load more" }),
      ).toBeNull();
      expect(
        candidateCursors.every(
          (value) => value === null || value === "opaque|next:page%",
        ),
      ).toBe(true);
      expect(candidateCursors.includes("opaque|next:page%")).toBe(hasNextPage);
      expect(reads).toBeLessThanOrEqual(6);
    } finally {
      bridge.token.next = tokenBefore;
    }
  },
  // Rendering full 250-node windows in both modes can take longer on a busy runner.
  120_000,
);

test("scrolling Inbox group headings preserves the focused triage entry and keyboard navigation", async () => {
  const user = userEvent.setup();
  const setInboxRead = vi.fn();
  const due = "2020-01-01T00:00:00Z";
  await renderReviewApp({
    inbox_attention: {
      entries: [1, 2].map((id) => ({
        id,
        reference: `T-KQ${id}`,
        title: `Scroll reminder ${id}`,
        kind: "reminder",
        from_value: "",
        to_value: due,
        timestamp: due,
        read: true,
        editing_agent: null,
      })),
      reviews: [],
      reminders: [1, 2].map((id) => ({
        reference: `T-KQ${id}`,
        due_at: due,
      })),
    },
    reminder: due,
    set_inbox_read: setInboxRead,
    find_tickets: [bulkTicket(1), bulkTicket(2)],
    show_ticket: ({ reference }: { reference: string }) =>
      bulkTicket(reference === "T-KQ1" ? 1 : 2),
  });
  fireEvent.click(screen.getByRole("button", { name: /^Inbox/ }));
  const first = await screen.findByRole("button", {
    name: /T-KQ1.*Scroll reminder 1.*Your reminder/,
  });
  const second = screen.getByRole("button", {
    name: /T-KQ2.*Scroll reminder 2.*Your reminder/,
  });
  fireEvent.click(first);
  first.focus();
  const heading = screen.getByRole("heading", { name: /Needs you/ });
  const scroller = first.closest(".inbox-body")!;
  let sectionTop = 4;
  const geometry = vi
    .spyOn(HTMLElement.prototype, "getBoundingClientRect")
    .mockImplementation(function (this: HTMLElement) {
      return {
        x: 0,
        y: 0,
        top: this.tagName === "SECTION" ? sectionTop : 0,
        left: 0,
        bottom: 36,
        right: 392,
        width: 392,
        height: 36,
        toJSON: () => ({}),
      };
    });
  try {
    for (const position of [-20, 4]) {
      sectionTop = position;
      fireEvent.scroll(scroller);
      expect(document.activeElement).toBe(first);
      expect(screen.getByRole("heading", { name: /Needs you/ })).toBe(heading);
      expect(first.closest(".inbox-entry")?.getAttribute("aria-current")).toBe(
        "true",
      );
    }
    await user.keyboard("j");
    await waitFor(() => {
      expect(second.closest(".inbox-entry")?.getAttribute("aria-current")).toBe(
        "true",
      );
      expect(document.activeElement).toBe(second);
    });
    await user.keyboard("e");
    await waitFor(() =>
      expect(setInboxRead).toHaveBeenCalledExactlyOnceWith(
        expect.objectContaining({ ids: [2], read: false }),
      ),
    );
  } finally {
    geometry.mockRestore();
  }
});

test.each(["unavailable", "mixed", "none"])(
  "Plan rows describe %s Ready work using Core availability",
  async (state) => {
    const plan = {
      id: "source-next-plan",
      name: "Source availability",
      archived: false,
    };
    const unavailable = bulkTicket(3, {
      title: "Unavailable Ready work",
      plan_id: plan.id,
      availability: state === "none" ? "Blocked" : "Ready",
      source: {
        ...reviewSource,
        unavailable: {
          code: "offline",
          message: "The source is offline.",
          since: "2026-11-16T00:00:00Z",
        },
      },
    });
    const usable = bulkTicket(2, {
      title: "Available Ready work",
      plan_id: plan.id,
      availability: "Ready",
    });
    const members = state === "mixed" ? [unavailable, usable] : [unavailable];
    await renderReviewApp({
      list_plans: [plan],
      find_tickets: members,
      show_plan: {
        plan,
        members: [],
        documents: [],
        counts: counted({ todo: members.length }),
        work_summary: {
          ready: state === "none" ? 0 : members.length,
          blocked: state === "none" ? 1 : 0,
          wrap_up: false,
          updated_at: null,
          latest_activity_at: null,
        },
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Plans" }));
    const cards = await screen.findByRole("list", { name: "Active Plans" });
    expect(within(cards).getByText(`0 of ${members.length} done`)).toBeTruthy();
    const stateLabel =
      state === "none" ? "1 blocked" : `${members.length} ready`;
    expect(await within(cards).findByText(stateLabel)).toBeTruthy();
    expect(within(cards).queryByText("Ready to wrap up")).toBeNull();
  },
);
