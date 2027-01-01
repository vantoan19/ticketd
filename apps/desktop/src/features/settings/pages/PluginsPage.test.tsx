// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render as renderScreen,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useState } from "react";
import { afterEach, expect, test, vi } from "vitest";
import { ChatRequestsContext } from "@/features/chats/use-chats";
import { workspaceClient } from "@/lib/api/workspace";
import { PluginFolderRequest } from "@/features/settings/plugins/PluginFolderRequest";
import {
  pluginFoldersClient,
  type InstalledPlugin,
} from "@/lib/api/plugin-folders";
import { PluginsPage } from "./PluginsPage";

Element.prototype.scrollIntoView ??= () => {};

import type { ReactElement } from "react";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";

function render(view: ReactElement) {
  return renderScreen(view, { wrapper: TestReads });
}

vi.mock(import("@/lib/api/plugin-folders"), async (load) => {
  const api = await load();
  return {
    ...api,
    pluginFoldersClient: {
      ...api.pluginFoldersClient,
      list: vi.fn(async (): Promise<InstalledPlugin[]> => []),
    },
  };
});
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock(import("@tauri-apps/api/event"), async (load) => ({
  ...(await load()),
  listen: vi.fn(),
}));
vi.mock(import("@/lib/api/plugins"), async (load) => {
  const api = await load();
  return {
    ...api,
    pluginsClient: { ...api.pluginsClient, tools: async () => [] },
  };
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.resetAllMocks();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

/** A date in words gets its year once that year is over, so tests that read one pin Today. */
function pinToday() {
  vi.useFakeTimers({
    toFake: ["Date"],
    now: new Date("2026-12-31T12:00:00Z"),
  });
}

const github = {
  id: "github",
  name: "GitHub",
  description: "GitHub access through the GitHub CLI",
  host: "github.com",
  opens: "Repositories your GitHub CLI login can access.",
  reads: "",
  asks: "",
  sign_in: "github_cli",
  uses_browser: false,
  status: "connected",
  account: { name: "sample-user", details: "github.com" },
};

const linear = {
  id: "linear",
  name: "Linear",
  description: "Find, read and write issues",
  host: "mcp.example.test",
  opens: "In the teams your API key opens.",
  reads: "Search, issues, comments, projects and teams.",
  asks: "Create or change issues and add comments.",
  sign_in: "browser_or_api_key",
  uses_browser: false,
  status: "disconnected",
  account: null,
};

const notion = {
  id: "notion",
  name: "Notion",
  description: "Pages, databases, and comments.",
  host: "mcp.notion.com",
  opens: "In the workspace you pick, private pages too.",
  reads:
    "Agents can search Notion and read its pages, databases, and comments.",
  asks: "Agents ask before creating or changing a page or adding a comment.",
  sign_in: "browser",
  uses_browser: false,
  status: "disconnected",
  account: null,
};

const harborFolder: InstalledPlugin["folder"] = {
  name: "harbor",
  display_name: "Harbor",
  version: "1.0",
  publisher: null,
  warnings: [],
  servers: [
    {
      name: "crm",
      type: "streamable-http",
      hosts: ["mcp.harbor.test"],
      address: "https://mcp.harbor.test/team",
      sign_in: [],
      sign_in_fields: [],
      tools: {},
      tickets: null,
      program: null,
    },
  ],
};

test("a command addition reveals the new package even behind a connector search", async () => {
  vi.mocked(invoke).mockResolvedValue(
    Array.from({ length: 9 }, (_, i) => ({
      ...linear,
      id: `plugin:office:mail-${i}`,
      name: `Office ${i}`,
    })),
  );
  vi.mocked(pluginFoldersClient.list).mockResolvedValue([]);
  const page = (folderRevision: number) => (
    <PluginsPage
      onOpenSourceControl={vi.fn()}
      folderRevision={folderRevision}
    />
  );
  const { rerender } = render(page(0));
  const query = await screen.findByRole<HTMLInputElement>("searchbox");
  fireEvent.change(query, { target: { value: "Missing" } });
  fireEvent.click(screen.getByRole("radio", { name: "Connectors" }));
  expect(screen.getByText(/No connectors match/)).toBeTruthy();
  vi.mocked(pluginFoldersClient.list).mockResolvedValue([
    {
      folder: harborFolder,
      origin: "/fixtures/harbor",
      revision: "harbor-added",
      approval_id: "harbor-added@approved-generation",
      development: false,
      changes_pending: false,
      removal_pending: false,
    },
  ]);
  rerender(page(1));
  expect(
    await screen.findByRole("button", { name: "Open Harbor" }),
  ).toBeTruthy();
  expect(query.value).toBe("");
});

test("the Plugins filter searches the connector and ticket source labels shown in a package row", async () => {
  vi.mocked(invoke).mockResolvedValue(
    Array.from({ length: 9 }, (_, i) => ({
      ...linear,
      id: `plugin:office:mail-${i}`,
      name: `Office ${i}`,
    })),
  );
  vi.mocked(pluginFoldersClient.list).mockResolvedValue([
    {
      folder: {
        ...harborFolder,
        servers: harborFolder.servers.map((server) => ({
          ...server,
          tickets: {
            id: "crm-queue",
            place: "Queue",
            items: { one: "customer request", many: "customer requests" },
          },
        })),
      },
      connectors: { crm: { id: "plugin:harbor:crm", name: "Harbor Inbox" } },
      origin: "/fixtures/harbor",
      revision: "harbor-added",
      approval_id: "harbor-added@approved-generation",
      development: false,
      changes_pending: false,
      removal_pending: false,
    },
  ]);
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  const query = await screen.findByRole("searchbox");
  await screen.findByRole("button", { name: "Open Harbor" });
  fireEvent.click(screen.getByRole("radio", { name: "Plugins" }));

  for (const value of [" Harbor Inbox ", "customer requests"]) {
    fireEvent.change(query, { target: { value } });
    expect(screen.getByRole("button", { name: "Open Harbor" })).toBeTruthy();
  }

  // The place is the container, not what the source brings in.
  fireEvent.change(query, { target: { value: "queue" } });
  expect(screen.getByText("No plugins match “queue”")).toBeTruthy();

  fireEvent.change(query, { target: { value: "Office" } });
  expect(screen.getByText("No plugins match “Office”")).toBeTruthy();
});

const logo = {
  light: "data:image/svg+xml;base64,TElHSFQ=",
  dark: null,
};
const pictured = (from: Partial<InstalledPlugin> = {}): InstalledPlugin => ({
  folder: {
    ...harborFolder,
    servers: harborFolder.servers.map((server) => ({
      ...server,
      tickets: {
        id: "crm-queue",
        place: "Queue",
        items: { one: "customer request", many: "customer requests" },
      },
    })),
  },
  connectors: { crm: { id: "plugin:harbor:crm", name: "Harbor CRM", logo } },
  logos: { plugin: logo, servers: {} },
  origin: "/fixtures/harbor",
  revision: "harbor-added",
  approval_id: "harbor-added@approved-generation",
  development: false,
  changes_pending: false,
  removal_pending: false,
  ...from,
});
const harborConnector = {
  ...linear,
  id: "plugin:harbor:crm",
  name: "Harbor CRM",
  plugin_name: "harbor",
  plugin_display_name: "Harbor",
  server_name: "crm",
};
const imageOf = (button: HTMLElement) =>
  button.querySelector("image")?.getAttribute("href");

test("a plugin's logo marks its row, its connector and its chips, and its items name the ticket source", async () => {
  vi.mocked(invoke).mockResolvedValue([harborConnector]);
  vi.mocked(pluginFoldersClient.list).mockResolvedValue([pictured()]);
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  const row = await screen.findByRole("button", { name: "Open Harbor" });
  expect(imageOf(row)).toBe(logo.light);
  expect(imageOf(screen.getByRole("button", { name: "Harbor CRM" }))).toBe(
    logo.light,
  );
  const brings = screen.getByRole("group", { name: "Brings" });
  expect(brings.querySelector("image")?.getAttribute("href")).toBe(logo.light);
  expect(within(brings).getByText("Customer requests")).toBeTruthy();
  expect(within(brings).queryByText("Queue")).toBeNull();
});

test("a plugin without a logo or names for its items keeps its icon and says issues", async () => {
  vi.mocked(invoke).mockResolvedValue([harborConnector]);
  const bare = pictured();
  vi.mocked(pluginFoldersClient.list).mockResolvedValue([
    {
      ...bare,
      folder: {
        ...bare.folder,
        servers: bare.folder.servers.map((server) => ({
          ...server,
          tickets: { id: "crm-queue", place: "Queue" },
        })),
      },
      connectors: { crm: { id: "plugin:harbor:crm", name: "Harbor CRM" } },
      logos: { plugin: null, servers: {} },
    },
  ]);
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  const row = await screen.findByRole("button", { name: "Open Harbor" });
  expect(row.querySelector("image")).toBeNull();
  expect(row.querySelector("svg")).toBeTruthy();
  const brings = screen.getByRole("group", { name: "Brings" });
  expect(within(brings).getByText("Issues")).toBeTruthy();
  expect(within(brings).queryByText("Queue")).toBeNull();
});

test("a stopped connector offers recovery when its package could not load", async () => {
  const user = userEvent.setup();
  vi.mocked(invoke).mockResolvedValue([
    {
      ...linear,
      id: "plugin:harbor:crm",
      name: "Harbor CRM",
      plugin_name: "harbor",
      plugin_changes_pending: true,
    },
    ...Array.from({ length: 8 }, (_, i) => ({
      ...linear,
      id: `plugin:office:mail-${i}`,
      name: `Office ${i}`,
    })),
  ]);
  vi.mocked(pluginFoldersClient.list)
    .mockRejectedValueOnce({ code: "offline" })
    .mockResolvedValue([
      {
        folder: harborFolder,
        origin: "/fixtures/harbor",
        revision: "harbor-review",
        approval_id: "harbor-review@approved-generation",
        development: false,
        changes_pending: true,
        removal_pending: false,
      },
    ]);
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  await user.click(await screen.findByRole("radio", { name: "Connectors" }));
  expect(screen.getByText("Stopped · Couldn’t load the plugin")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Open Harbor CRM" })).toBeNull();
  await user.click(screen.getByRole("button", { name: "Retry" }));
  await user.click(
    await screen.findByRole("button", { name: "Open Harbor CRM" }),
  );
  expect(await screen.findByRole("heading", { name: "Harbor" })).toBeTruthy();
});

test("pending plugin changes take precedence over an expired sign-in", async () => {
  vi.mocked(invoke).mockResolvedValue([
    {
      ...linear,
      id: "plugin:harbor:crm",
      name: "Harbor CRM",
      plugin_name: "harbor",
      plugin_display_name: "Harbor",
      server_name: "crm",
      plugin_changes_pending: true,
      status: "sign_in_again",
      sign_in: "api_key",
    },
  ]);
  vi.mocked(pluginFoldersClient.list).mockResolvedValue([
    {
      folder: harborFolder,
      origin: "/fixtures/harbor",
      revision: "harbor-review",
      approval_id: "harbor-review@approved-generation",
      development: false,
      changes_pending: true,
      removal_pending: false,
    },
  ]);
  const user = userEvent.setup();
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  const connectors = within(
    await screen.findByRole("list", { name: "Connectors" }),
  );
  expect(
    connectors.queryByRole("button", { name: "Sign in again" }),
  ).toBeNull();
  expect(connectors.getByText("Stopped with Harbor")).toBeTruthy();
  expect(connectors.queryByText(/Sign-in ended/)).toBeNull();
  const review = screen.getByRole("button", {
    name: "Review changes to Harbor",
  });
  review.focus();
  await user.keyboard("{Enter}");

  expect(await screen.findByRole("heading", { name: "Harbor" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Review changes…" })).toBeTruthy();
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("leaving a plugin preserves focus on a connector reached before the next frame", async () => {
  vi.mocked(invoke).mockResolvedValue([{ ...notion, status: "connected" }]);
  vi.mocked(pluginFoldersClient.list).mockResolvedValue([
    {
      folder: harborFolder,
      origin: "/fixtures/harbor",
      revision: "harbor-review",
      approval_id: "harbor-review@approved-generation",
      development: false,
      changes_pending: false,
      removal_pending: false,
    },
  ]);
  const user = userEvent.setup();
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  await user.click(await screen.findByRole("button", { name: "Open Harbor" }));

  vi.useFakeTimers({
    toFake: ["requestAnimationFrame", "cancelAnimationFrame"],
  });
  try {
    fireEvent.click(screen.getByRole("button", { name: "Back to Plugins" }));
    const next = screen.getByRole("button", { name: "Notion" });
    next.focus();
    act(() => vi.advanceTimersToNextFrame());
    expect(document.activeElement).toBe(next);
  } finally {
    vi.useRealTimers();
  }

  await user.keyboard("{Enter}");
  expect(await screen.findByRole("heading", { name: "Notion" })).toBeTruthy();
});

function holdOverlayExit(slot: string) {
  vi.stubGlobal("CSS", { escape: (value: string) => value });
  const actualStyle = window.getComputedStyle;
  // jsdom does not run CSS animations. Hold the overlay at its exit.
  vi.spyOn(window, "getComputedStyle").mockImplementation((element, pseudo) => {
    const native = actualStyle(element, pseudo);
    if (element.getAttribute("data-slot") !== slot) return native;
    return new Proxy(native, {
      get(target, key) {
        if (key === "animationName")
          return element.getAttribute("data-state") === "closed"
            ? "test-exit"
            : "test-enter";
        const value: unknown = Reflect.get(target, key, target);
        return typeof value === "function" ? value.bind(target) : value;
      },
    });
  });
}

function finishOverlayExit(element: HTMLElement) {
  const exit = new Event("animationend", { bubbles: true });
  Object.defineProperty(exit, "animationName", { value: "test-exit" });
  fireEvent(element, exit);
}

test.each([
  ["Open Harbor", "Harbor", "context-menu-content"],
  ["More for Harbor", "Harbor", "dropdown-menu-content"],
])(
  "Open from %s focuses %s after the action menu exits and Back returns to the opener",
  async (trigger, title, slot) => {
    holdOverlayExit(slot);
    vi.mocked(invoke).mockResolvedValue([{ ...notion, status: "connected" }]);
    vi.mocked(pluginFoldersClient.list).mockResolvedValue([
      {
        folder: harborFolder,
        origin: "/fixtures/harbor",
        revision: "harbor-review",
        approval_id: "harbor-review@approved-generation",
        development: false,
        changes_pending: false,
        removal_pending: false,
      },
    ]);
    const user = userEvent.setup();
    render(<PluginsPage onOpenSourceControl={vi.fn()} />);

    const opener = await screen.findByRole("button", { name: trigger });
    opener.focus();
    await user.keyboard(
      slot === "context-menu-content" ? "{Shift>}{F10}{/Shift}" : "{Enter}",
    );
    const menu = await screen.findByRole("menu");
    await user.keyboard("{Enter}");
    expect(menu.isConnected).toBe(true);
    expect(menu.getAttribute("data-state")).toBe("closed");
    expect(screen.queryByRole("heading", { level: 1, name: title })).toBeNull();

    finishOverlayExit(menu);
    const heading = await screen.findByRole("heading", {
      level: 1,
      name: title,
    });
    expect(document.activeElement).toBe(heading);
    await user.keyboard("{Escape}");
    await waitFor(() => expect(document.activeElement).toBe(opener));
  },
);

test("canceling Disconnect from the keyboard context menu returns to the connector row", async () => {
  vi.mocked(invoke).mockResolvedValue([{ ...notion, status: "connected" }]);
  const user = userEvent.setup();
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  const opener = await screen.findByRole("button", { name: "Notion" });
  opener.focus();
  await user.keyboard("{Shift>}{F10}{/Shift}{End}{Enter}");
  const confirmation = await screen.findByRole("alertdialog", {
    name: "Disconnect Notion?",
  });
  await user.click(
    within(confirmation).getByRole("button", { name: "Cancel" }),
  );
  await waitFor(() => expect(document.activeElement).toBe(opener));
});

test("a CLI add request waits until the connector sign-in dialog finishes leaving", async () => {
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  holdOverlayExit("dialog-content");
  vi.mocked(listen).mockResolvedValue(vi.fn());
  const origin = "/fixtures/harbor";
  let queued: string | null = null;
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "list_plugin_connectors":
        return [notion];
      case "take_plugin_folder_request": {
        const folder = queued;
        queued = null;
        return folder;
      }
      case "plugin_folder_prepare":
        return {
          id: "harbor-preview",
          approval_id: "harbor-preview@staged-generation",
          folder: harborFolder,
          origin,
        };
      case "plugin_folder_cancel":
        return null;
      default:
        throw new Error(command);
    }
  });
  function SettingsWithCliRequests() {
    const [paused, setPaused] = useState(false);
    return (
      <>
        <PluginsPage
          onOpenSourceControl={vi.fn()}
          onFolderReviewChange={setPaused}
        />
        <PluginFolderRequest paused={paused} onAdded={vi.fn()} />
      </>
    );
  }
  render(<SettingsWithCliRequests />);

  fireEvent.click(
    await screen.findByRole("button", { name: "Connect Notion" }),
  );
  const signIn = await screen.findByRole("dialog", { name: "Connect Notion" });
  const request = vi
    .mocked(listen)
    .mock.calls.find(([event]) => event === "plugin-folder-request")?.[1];
  expect(request).toBeDefined();
  queued = origin;
  await act(async () =>
    request?.({ event: "plugin-folder-request", id: 1, payload: undefined }),
  );
  expect(screen.getByRole("dialog")).toBe(signIn);

  fireEvent.click(within(signIn).getByRole("button", { name: "Cancel" }));
  expect(signIn.isConnected).toBe(true);
  expect(signIn.getAttribute("data-state")).toBe("closed");
  expect(invoke).not.toHaveBeenCalledWith("plugin_folder_prepare", {
    folder: origin,
  });

  finishOverlayExit(signIn);
  const review = await screen.findByRole("dialog", { name: "Add Harbor?" });
  expect(signIn.isConnected).toBe(false);
  expect(screen.getByRole("dialog")).toBe(review);
});

test("a first visit shows how connectors work and uses the existing GitHub CLI login", async () => {
  vi.mocked(invoke).mockResolvedValue([github, linear]);
  const openSourceControl = vi.fn();
  render(<PluginsPage onOpenSourceControl={openSourceControl} />);

  expect(await screen.findByText("sample-user · Your gh login")).toBeTruthy();
  expect(screen.getByTestId("plugins-picture")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Connect GitHub" })).toBeNull();
  expect(screen.getByRole("button", { name: "More for GitHub" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "More for Linear" })).toBeNull();
  expect(
    screen.queryByRole("button", { name: "Open in Source Control" }),
  ).toBeNull();
  fireEvent.click(screen.getByText("sample-user · Your gh login"));
  expect(openSourceControl).toHaveBeenCalledOnce();
});

test("the keyboard opens a connector before reaching its separate menu", async () => {
  vi.mocked(invoke).mockResolvedValue([
    {
      ...notion,
      status: "connected",
      account: { name: "Sample workspace", details: null },
    },
    linear,
  ]);
  const user = userEvent.setup();
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  const openNotion = await screen.findByRole("button", { name: "Notion" });
  const more = screen.getByRole("button", { name: "More for Notion" });

  more.focus();
  await user.tab({ shift: true });
  expect(document.activeElement).toBe(openNotion);
  await user.keyboard("{Enter}");
  await screen.findByRole("heading", { name: "Notion" });
  await user.click(screen.getByRole("button", { name: "Back to Plugins" }));
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Notion" }),
    ),
  );

  await user.tab();
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "More for Notion" }),
  );
  await user.keyboard("{Enter}");
  expect(
    await screen.findByRole("menuitem", { name: "Try it in a Chat" }),
  ).toBeTruthy();
  await user.keyboard("{Escape}");

  await user.tab();
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Linear" }),
  );
  await user.tab();
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Connect Linear" }),
  );
  await user.tab({ shift: true });
  await user.keyboard("{Enter}");
  expect(
    await screen.findByRole("dialog", { name: "Connect Linear" }),
  ).toBeTruthy();
});

/** The title block of the open connector page, where its account line sits. */
function pageHeader(name: string) {
  const header = screen.getByRole("heading", { name }).closest("header");
  if (!header) throw new Error(`${name} must have a details header`);
  return within(header);
}

test("a refused key stays selected and out of the failure, and a valid key can be disconnected", async () => {
  const syntheticKey = "fake-linear-key";
  const connected = {
    ...linear,
    status: "session_only",
    account: { name: "Sample Viewer", details: "Sample Studio" },
  };
  let current: typeof linear | typeof connected = linear;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "list_plugin_connectors") return [github, current];
    if (command === "connect_plugin_connector") {
      if (args && "key" in args && args.key === syntheticKey) {
        throw {
          code: "sign_in_refused",
          message: `The service echoed ${syntheticKey}`,
        };
      }
      current = connected;
      return current;
    }
    if (command === "disconnect_plugin_connector") {
      current = linear;
      return current;
    }
    return [];
  });
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  fireEvent.click(
    await screen.findByRole("button", { name: "Connect Linear" }),
  );
  const dialog = within(screen.getByRole("dialog", { name: "Connect Linear" }));
  expect(dialog.getByText(/Agents read whatever the key opens/)).toBeTruthy();
  expect(
    dialog.getByText(/ask before they change anything or publish a ticket/),
  ).toBeTruthy();
  expect(dialog.getByText(/keychain/)).toBeTruthy();
  expect(dialog.getAllByRole("listitem")).toHaveLength(2);
  expect(dialog.getByRole("button", { name: "Use your browser" })).toBeTruthy();
  expect(dialog.getByPlaceholderText("lin_api_…")).toBeTruthy();

  const keyField = dialog.getByLabelText(
    "Paste the key here",
  ) as HTMLInputElement;
  expect(keyField.type).toBe("password");
  fireEvent.change(keyField, { target: { value: syntheticKey } });
  fireEvent.click(dialog.getByRole("button", { name: "Connect" }));

  expect(await dialog.findByText("Linear refused this key.")).toBeTruthy();
  expect(
    dialog.getByTestId("connector-connection-marks").getAttribute("data-state"),
  ).toBe("broken");
  // The refused key stays, selected, so pasting another replaces it.
  expect(keyField.value).toBe(syntheticKey);
  expect(document.activeElement).toBe(keyField);
  expect([keyField.selectionStart, keyField.selectionEnd]).toEqual([
    0,
    syntheticKey.length,
  ]);
  expect(dialog.queryByText("Paste an API key to connect.")).toBeNull();
  expect(
    dialog
      .getByRole("button", { name: "Connect" })
      .getAttribute("aria-disabled"),
  ).not.toBe("true");
  fireEvent.click(dialog.getByRole("button", { name: "Details" }));
  expect(dialog.queryByText(syntheticKey, { exact: false })).toBeNull();
  expect(vi.mocked(invoke)).toHaveBeenCalledWith("connect_plugin_connector", {
    connectorId: "linear",
    key: syntheticKey,
  });

  fireEvent.change(keyField, { target: { value: "second-fake-key" } });
  fireEvent.click(dialog.getByRole("button", { name: "Connect" }));
  await screen.findByRole("heading", { name: "Linear" });
  // One line under the title names the workspace and the account.
  expect(
    pageHeader("Linear").getByText("Sample Studio · Sample Viewer"),
  ).toBeTruthy();
  expect(screen.getByText("mcp.example.test")).toBeTruthy();
  expect(screen.getByText(/until ticketd closes/)).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Back to Plugins" }));
  const more = await screen.findByRole("button", { name: "More for Linear" });
  await waitFor(() => expect(document.activeElement).toBe(more));
  fireEvent.keyDown(more, { key: "Enter" });
  fireEvent.click(await screen.findByRole("menuitem", { name: "Disconnect…" }));
  const confirm = within(
    await screen.findByRole("alertdialog", { name: "Disconnect Linear?" }),
  );
  fireEvent.click(confirm.getByRole("button", { name: "Disconnect" }));
  expect(
    await screen.findByRole("button", { name: "Connect Linear" }),
  ).toBeTruthy();
  expect(screen.queryByText(/Sample Studio/)).toBeNull();
  expect(vi.mocked(invoke)).toHaveBeenCalledWith(
    "disconnect_plugin_connector",
    {
      connectorId: "linear",
    },
  );
});

test.each([
  ["sign_in_again", "Sign-in ended"],
  ["unavailable", "Keychain unavailable"],
  ["keychain_locked", "Keychain locked"],
])("a saved %s sign-in can still be disconnected", async (status, label) => {
  let current = {
    ...linear,
    status,
    account: { name: "Sample Studio", details: null } as {
      name: string;
      details: string | null;
    } | null,
  };
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "list_plugin_connectors") return [current];
    if (command === "disconnect_plugin_connector") {
      current = linear;
      return linear;
    }
    return [];
  });
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  await screen.findByRole("button", { name: "Linear" });
  fireEvent.click(screen.getByText("Linear", { exact: true }));
  const header = screen
    .getByRole("heading", { name: "Linear" })
    .closest("header");
  if (!header) throw new Error("Linear must have a details header");
  expect(within(header).getByText(label)).toBeTruthy();
  if (status === "sign_in_again") {
    expect(screen.getByRole("button", { name: "Sign in again" })).toBeTruthy();
  }

  fireEvent.click(screen.getByRole("button", { name: "Disconnect…" }));
  const confirm = within(
    await screen.findByRole("alertdialog", { name: "Disconnect Linear?" }),
  );
  fireEvent.click(confirm.getByRole("button", { name: "Disconnect" }));
  expect(
    await screen.findByRole("button", { name: "Connect Linear" }),
  ).toBeTruthy();
});

test("an ended sign-in appears once at the top of the connector directory", async () => {
  pinToday();
  vi.mocked(invoke).mockResolvedValueOnce([
    github,
    {
      ...linear,
      status: "sign_in_again",
      sign_in_ended_at: "2026-12-25T12:00:00Z",
    },
  ]);
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  const action = await screen.findByRole("button", { name: "Sign in again" });
  const directory = screen.getByRole("list", { name: "Connectors" });
  const [expired, ordinary] = within(directory).getAllByRole("listitem");
  expect(expired?.contains(action)).toBe(true);
  expect(expired?.textContent).toContain("Linear");
  expect(expired?.textContent).toContain("Sign-in ended Dec 25");
  expect(expired?.textContent).toContain("Agents can’t use it now.");
  expect(ordinary?.textContent).toContain("GitHub");
  expect(
    within(directory).getAllByText("Linear", { exact: true }),
  ).toHaveLength(1);
  expect(screen.queryByTestId("plugins-picture")).toBeNull();
  fireEvent.click(action);
  expect(
    screen.getByRole("dialog", { name: "Sign in again to Linear" }),
  ).toBeTruthy();
});

test("a saved keychain lock can be refreshed from Linear’s detail without disconnecting", async () => {
  const account = { name: "Sample Viewer", details: "Sample Studio" };
  let status = "keychain_locked";
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "list_plugin_connectors")
      return [{ ...linear, status, account }];
    return [];
  });
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  const openLinear = await screen.findByRole("button", { name: "Linear" });
  fireEvent.click(openLinear);

  expect(
    await screen.findByText(/unlock this computer’s keychain/i),
  ).toBeTruthy();
  expect(
    pageHeader("Linear").getByText("Sample Studio · Sample Viewer"),
  ).toBeTruthy();
  status = "connected";
  fireEvent.click(screen.getByRole("button", { name: "Check again" }));
  expect(await screen.findByText("Connected", { exact: true })).toBeTruthy();
  expect(
    pageHeader("Linear").getByText("Sample Studio · Sample Viewer"),
  ).toBeTruthy();
  expect(invoke).not.toHaveBeenCalledWith(
    "disconnect_plugin_connector",
    expect.anything(),
  );
});

test("successfully signing in again focuses the updated Linear details", async () => {
  const account = { name: "Sample Viewer", details: "Sample Studio" };
  let current = { ...linear, status: "sign_in_again", account };
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "list_plugin_connectors") return [current];
    if (command === "connect_plugin_connector") {
      current = { ...current, status: "connected" };
      return current;
    }
    return [];
  });
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  await screen.findByRole("button", { name: "Linear" });
  fireEvent.click(screen.getByText("Linear", { exact: true }));
  fireEvent.click(screen.getByRole("button", { name: "Sign in again" }));
  const dialog = within(
    screen.getByRole("dialog", { name: "Sign in again to Linear" }),
  );
  const key = dialog.getByLabelText("Paste the key here");
  await waitFor(() => expect(document.activeElement).toBe(key));
  fireEvent.change(key, { target: { value: "replacement-key" } });
  fireEvent.click(dialog.getByRole("button", { name: "Sign in again" }));

  expect(await screen.findByText("Connected", { exact: true })).toBeTruthy();
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("heading", { name: "Linear" }),
    ),
  );
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((accept, decline) => {
    resolve = accept;
    reject = decline;
  });
  return { promise, resolve, reject };
}

const browserAttempt = {
  attempt_id: "6a145c75-1f3a-4488-a569-dbce92d2dbf5",
  host: "sign-in.example.test",
};

test("browser sign-in discloses the discovered host, can open again, and ends in connector details", async () => {
  const connected = { ...linear, status: "connected", uses_browser: true };
  const result = deferred<typeof connected>();
  vi.mocked(invoke)
    .mockResolvedValueOnce([github, linear])
    .mockResolvedValueOnce(browserAttempt)
    .mockResolvedValueOnce(undefined)
    .mockReturnValueOnce(result.promise)
    .mockResolvedValueOnce(undefined);
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  fireEvent.click(
    await screen.findByRole("button", { name: "Connect Linear" }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Use your browser" }));
  expect(await screen.findByText(browserAttempt.host)).toBeTruthy();
  expect(invoke).not.toHaveBeenCalledWith(
    "open_plugin_connector_browser",
    expect.anything(),
  );
  fireEvent.click(screen.getByRole("button", { name: "Continue in browser" }));
  expect(await screen.findByText("Waiting for Linear")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Open again" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("open_plugin_connector_browser", {
      attemptId: browserAttempt.attempt_id,
    }),
  );

  result.resolve(connected);
  const success = within(
    await screen.findByRole("dialog", { name: "Connected to Linear" }),
  );
  fireEvent.click(success.getByText("Close"));
  expect(
    await screen.findByText("In your browser", { exact: true }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Disconnect…" }));
  const confirm = within(
    await screen.findByRole("alertdialog", { name: "Disconnect Linear?" }),
  );
  expect(confirm.getByText(/Agents can’t use it anymore/)).toBeTruthy();
});

test.each(["succeeds", "fails"])(
  "opening Notion while the Linear dialog closes starts a new sign-in when Linear %s",
  async (outcome) => {
    const connected = { ...linear, status: "connected", uses_browser: true };
    const result = deferred<typeof connected>();
    let current = linear;
    vi.mocked(invoke).mockImplementation(async (command) => {
      if (command === "list_plugin_connectors") return [current, notion];
      if (command === "prepare_plugin_connector_browser") return browserAttempt;
      if (command === "finish_plugin_connector_browser") return result.promise;
      return undefined;
    });
    render(<PluginsPage onOpenSourceControl={vi.fn()} />);

    const connectNotion = await screen.findByRole("button", {
      name: "Connect Notion",
    });
    fireEvent.click(screen.getByRole("button", { name: "Connect Linear" }));
    fireEvent.click(screen.getByRole("button", { name: "Use your browser" }));
    fireEvent.click(
      await screen.findByRole("button", { name: "Continue in browser" }),
    );

    let closeLinear: HTMLElement;
    if (outcome === "succeeds") {
      current = connected;
      result.resolve(connected);
      const success = await screen.findByRole("dialog", {
        name: "Connected to Linear",
      });
      closeLinear = within(success).getByText("Close");
    } else {
      result.reject({
        code: "browser_sign_in_denied",
        message: "Sign-in denied in the browser.",
      });
      await screen.findByText(
        "You or your organization declined this sign-in. Nothing was saved.",
      );
      const failure = screen.getByRole("dialog", { name: "Connect Linear" });
      closeLinear = within(failure).getByRole("button", { name: "Cancel" });
    }

    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
      // Radix defers close autofocus even when there is no exit animation.
      fireEvent.click(closeLinear);
      fireEvent.click(connectNotion);
      expect(
        screen.queryByRole("dialog", { name: "Connect Notion" }),
      ).toBeNull();
      await act(async () => {
        await vi.runOnlyPendingTimersAsync();
      });
    } finally {
      vi.useRealTimers();
    }

    const dialog = within(
      screen.getByRole("dialog", { name: "Connect Notion" }),
    );
    expect(document.activeElement).toBe(
      dialog.getByRole("button", { name: "Continue in browser" }),
    );
    expect(dialog.queryByRole("alert")).toBeNull();
    expect(invoke).not.toHaveBeenCalledWith(
      "prepare_plugin_connector_browser",
      {
        connectorId: "notion",
      },
    );

    fireEvent.click(dialog.getByRole("button", { name: "Cancel" }));
    expect(
      await screen.findByRole("button", { name: "Connect Notion" }),
    ).toBeTruthy();
    if (outcome === "succeeds") {
      expect(
        await screen.findByRole("button", { name: "More for Linear" }),
      ).toBeTruthy();
      expect(
        screen.queryByRole("button", { name: "Connect Linear" }),
      ).toBeNull();
    } else {
      expect(
        screen.getByRole("button", { name: "Connect Linear" }),
      ).toBeTruthy();
    }
  },
);

test("choosing Notion as the Linear dialog finishes closing opens it then, not after a later dialog", async () => {
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "list_plugin_connectors" ? [linear, notion] : undefined,
  );
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  const connectNotion = await screen.findByRole("button", {
    name: "Connect Notion",
  });
  fireEvent.click(screen.getByRole("button", { name: "Connect Linear" }));

  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    await act(async () => {
      // The exit finishes, and the click lands before React draws the page without the dialog.
      vi.runOnlyPendingTimers();
      connectNotion.click();
    });
  } finally {
    vi.useRealTimers();
  }

  const next = within(await screen.findByRole("dialog"));
  expect(next.getByRole("heading", { name: "Connect Notion" })).toBeTruthy();
  fireEvent.click(next.getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});

test("opening connected Notion during Linear's exit keeps Notion details selected", async () => {
  const connectedNotion = {
    ...notion,
    status: "connected",
    uses_browser: true,
  };
  const connectedLinear = {
    ...linear,
    status: "connected",
    uses_browser: true,
  };
  let current = linear;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "list_plugin_connectors") return [current, connectedNotion];
    if (command === "prepare_plugin_connector_browser") return browserAttempt;
    if (command === "finish_plugin_connector_browser") {
      current = connectedLinear;
      return current;
    }
    return undefined;
  });
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  const openNotion = await screen.findByRole("button", { name: "Notion" });
  fireEvent.click(screen.getByRole("button", { name: "Connect Linear" }));
  fireEvent.click(screen.getByRole("button", { name: "Use your browser" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Continue in browser" }),
  );
  const success = await screen.findByRole("dialog", {
    name: "Connected to Linear",
  });

  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    fireEvent.click(within(success).getByText("Close"));
    fireEvent.click(openNotion);
    await act(async () => {
      await vi.runOnlyPendingTimersAsync();
    });
  } finally {
    vi.useRealTimers();
  }
  const heading = screen.getByRole("heading", { name: "Notion" });
  await waitFor(() => expect(document.activeElement).toBe(heading));
  fireEvent.click(screen.getByRole("button", { name: "Back to Plugins" }));
  expect(
    await screen.findByRole("button", { name: "More for Linear" }),
  ).toBeTruthy();
});

test("Notion shows browser consent and the verified workspace without offering an API key", async () => {
  const connected = {
    ...notion,
    status: "connected",
    uses_browser: true,
    account: { name: "Sample Person", details: "Sample Notion Workspace" },
  };
  let current: typeof notion | typeof connected = notion;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "list_plugin_connectors") return [github, linear, current];
    if (command === "prepare_plugin_connector_browser") return browserAttempt;
    if (command === "finish_plugin_connector_browser") {
      current = connected;
      return current;
    }
    if (command === "open_plugin_connector_browser") return undefined;
    return [];
  });
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  fireEvent.click(
    await screen.findByRole("button", { name: "Connect Notion" }),
  );
  const initial = within(
    screen.getByRole("dialog", { name: "Connect Notion" }),
  );
  expect(initial.getByText(/private pages too/)).toBeTruthy();
  expect(initial.getByText("The sign-in stays on this computer")).toBeTruthy();
  expect(initial.queryByLabelText("Paste the key here")).toBeNull();
  fireEvent.click(initial.getByRole("button", { name: "Continue in browser" }));

  expect(await screen.findByText(browserAttempt.host)).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("prepare_plugin_connector_browser", {
    connectorId: "notion",
  });
  expect(screen.queryByRole("button", { name: "Use an API key" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Open browser" }));
  const success = within(
    await screen.findByRole("dialog", { name: "Connected to Notion" }),
  );
  expect(
    success.getByText("Sample Notion Workspace · Sample Person"),
  ).toBeTruthy();
  expect(success.getAllByRole("button", { name: "Close" })).toHaveLength(2);
  fireEvent.click(success.getByLabelText("Close"));

  const details = within(
    await screen.findByRole("region", { name: "Details" }),
  );
  // The account is one line under the title, not a row of Details.
  expect(
    pageHeader("Notion").getByText("Sample Notion Workspace · Sample Person"),
  ).toBeTruthy();
  expect(details.getByText("Signed in")).toBeTruthy();
  expect(details.getByText("In your browser")).toBeTruthy();
  expect(details.getByText("mcp.notion.com")).toBeTruthy();
  expect(details.getByText("Comes with")).toBeTruthy();
  for (const gone of ["Account", "Workspace", "Server URL", "Sign-in method"])
    expect(details.queryByText(gone)).toBeNull();
  expect(screen.queryByRole("region", { name: "Try in a Chat" })).toBeNull();
});

test("Notion explains an incompatible tool list without revealing the service response", async () => {
  vi.mocked(invoke)
    .mockResolvedValueOnce([notion])
    .mockResolvedValueOnce({ ...browserAttempt, host: "mcp.notion.com" })
    .mockResolvedValueOnce(undefined)
    .mockRejectedValueOnce({
      code: "sign_in_no_compatible_tools",
      message: "planted-provider-secret",
    });
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  fireEvent.click(
    await screen.findByRole("button", { name: "Connect Notion" }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Continue in browser" }));
  await screen.findByRole("button", { name: "Open browser" });
  fireEvent.click(screen.getByRole("button", { name: "Open browser" }));
  expect(await screen.findByText(/no compatible tools/i)).toBeTruthy();
  expect(screen.queryByText(/planted-provider-secret/)).toBeNull();
});

test("Jira and Confluence use one site-scoped sign-in and explain organization denial", async () => {
  const atlassian = {
    ...notion,
    id: "atlassian",
    name: "Jira and Confluence",
    host: "mcp.atlassian.com",
    opens: "On the sites you pick.",
  };
  vi.mocked(invoke)
    .mockResolvedValueOnce([atlassian])
    .mockResolvedValueOnce({ ...browserAttempt, host: "auth.atlassian.com" })
    .mockResolvedValueOnce(undefined)
    .mockRejectedValueOnce({
      code: "atlassian_admin_approval",
      message: "planted-provider-secret",
    });
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  fireEvent.click(
    await screen.findByRole("button", { name: "Connect Jira and Confluence" }),
  );
  const dialog = screen.getByRole("dialog", {
    name: "Connect Jira and Confluence",
  });
  expect(dialog.dataset.size).toBe("sm");
  expect(dialog.textContent).toContain("One sign-in for both");
  expect(dialog.textContent).toContain("ticketd connects to mcp.atlassian.com");
  expect(within(dialog).getByText("On the sites you pick.")).toBeTruthy();
  expect(
    within(dialog)
      .getAllByRole("listitem")
      .map((item) => item.querySelector("strong")?.textContent),
  ).toEqual([
    "Agents can open whatever you can",
    "In your Chats, agents read without asking",
    "They ask before they send or change anything",
    "The sign-in stays on this computer",
  ]);
  expect(invoke).not.toHaveBeenCalledWith(
    "prepare_plugin_connector_browser",
    expect.anything(),
  );
  fireEvent.click(screen.getByRole("button", { name: "Continue in browser" }));
  expect(await screen.findByText("auth.atlassian.com")).toBeTruthy();
  expect(dialog.textContent).toContain("You sign in at auth.atlassian.com");
  expect(dialog.textContent).not.toContain("mcp.atlassian.com");
  expect(invoke).not.toHaveBeenCalledWith(
    "open_plugin_connector_browser",
    expect.anything(),
  );
  expect(invoke).toHaveBeenCalledWith("prepare_plugin_connector_browser", {
    connectorId: "atlassian",
  });
  fireEvent.click(screen.getByRole("button", { name: "Open browser" }));
  expect(
    await screen.findByText(
      "Ask an Atlassian administrator to allow ticketd for your organization.",
    ),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Use an API key" })).toBeNull();
  expect(screen.queryByText(/planted-provider-secret/)).toBeNull();
});

test.each(["denied", "cancelled"])(
  "a browser sign-in that is %s leaves the connector disconnected",
  async (outcome) => {
    const result = deferred<never>();
    vi.mocked(invoke)
      .mockResolvedValueOnce([linear])
      .mockResolvedValueOnce(browserAttempt)
      .mockResolvedValueOnce(undefined)
      .mockReturnValueOnce(result.promise)
      .mockResolvedValueOnce(true);
    render(<PluginsPage onOpenSourceControl={vi.fn()} />);

    fireEvent.click(
      await screen.findByRole("button", { name: "Connect Linear" }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Use your browser" }));
    fireEvent.click(
      await screen.findByRole("button", { name: "Continue in browser" }),
    );
    const waiting = await screen.findByRole("dialog", {
      name: "Waiting for Linear",
    });
    if (outcome === "denied") {
      result.reject({
        code: "browser_sign_in_denied",
        message: "planted-provider-secret",
      });
      expect(
        await screen.findByText(
          "You or your organization declined this sign-in. Nothing was saved.",
        ),
      ).toBeTruthy();
      fireEvent.click(screen.getByRole("button", { name: "Details" }));
      expect(screen.queryByText(/planted-provider-secret/)).toBeNull();
    }
    fireEvent.click(within(waiting).getByRole("button", { name: "Cancel" }));
    expect(
      await screen.findByRole("button", { name: "Connect Linear" }),
    ).toBeTruthy();
    if (outcome === "cancelled") {
      expect(invoke).toHaveBeenCalledWith("cancel_plugin_connector_browser", {
        attemptId: browserAttempt.attempt_id,
      });
      result.reject({ code: "browser_sign_in_cancelled" });
    }
    expect(screen.queryByRole("button", { name: "Open Linear" })).toBeNull();
  },
);

test.each(["finish first", "cancel first"])(
  "cancelling browser sign-in closes the dialog when %s",
  async (order) => {
    const result = deferred<never>();
    const cancellation = deferred<boolean>();
    vi.mocked(invoke)
      .mockResolvedValueOnce([linear])
      .mockResolvedValueOnce(browserAttempt)
      .mockResolvedValueOnce(undefined)
      .mockReturnValueOnce(result.promise)
      .mockReturnValueOnce(cancellation.promise);
    render(<PluginsPage onOpenSourceControl={vi.fn()} />);

    fireEvent.click(
      await screen.findByRole("button", { name: "Connect Linear" }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Use your browser" }));
    fireEvent.click(
      await screen.findByRole("button", { name: "Continue in browser" }),
    );
    const waiting = await screen.findByRole("dialog", {
      name: "Waiting for Linear",
    });
    fireEvent.click(within(waiting).getByRole("button", { name: "Cancel" }));

    if (order === "finish first") {
      await act(async () => {
        result.reject({
          code: "browser_sign_in_cancelled",
          message: "Browser sign-in was cancelled.",
        });
      });
    }
    cancellation.resolve(true);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    if (order === "cancel first") {
      result.reject({ code: "browser_sign_in_cancelled" });
    }
    expect(screen.getByRole("button", { name: "Connect Linear" })).toBeTruthy();
  },
);

test.each(["finish first", "cancel first"])(
  "cancelling during browser sign-in commit preserves the connection when %s",
  async (order) => {
    const connected = { ...linear, status: "connected", uses_browser: true };
    const result = deferred<typeof connected>();
    const cancellation = deferred<boolean>();
    vi.mocked(invoke)
      .mockResolvedValueOnce([linear])
      .mockResolvedValueOnce(browserAttempt)
      .mockResolvedValueOnce(undefined)
      .mockReturnValueOnce(result.promise)
      .mockReturnValueOnce(cancellation.promise);
    render(<PluginsPage onOpenSourceControl={vi.fn()} />);

    fireEvent.click(
      await screen.findByRole("button", { name: "Connect Linear" }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Use your browser" }));
    fireEvent.click(
      await screen.findByRole("button", { name: "Continue in browser" }),
    );
    const waiting = await screen.findByRole("dialog", {
      name: "Waiting for Linear",
    });
    fireEvent.click(within(waiting).getByRole("button", { name: "Cancel" }));

    if (order === "cancel first") {
      await act(async () => {
        cancellation.resolve(false);
      });
    }
    result.resolve(connected);
    const dialog = await screen.findByRole("dialog", {
      name: "Connected to Linear",
    });
    if (order === "finish first") cancellation.resolve(false);
    fireEvent.click(within(dialog).getByText("Close"));
    expect(
      await screen.findByText("In your browser", { exact: true }),
    ).toBeTruthy();
  },
);

test("recent connector activity shows the last use and opens the recorded Chat", async () => {
  const lastUse = new Date().toISOString();
  const requestChat = vi.fn();
  const signal = fakeChangeSignal();
  let called = false;
  let fails = false;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (fails) throw { code: "unavailable", message: "Fixture unavailable" };
    if (command === "list_plugin_connectors") {
      return [
        github,
        {
          ...linear,
          status: "connected",
          account: { name: "Synthetic account", details: null },
          last_used_at: called ? lastUse : null,
        },
      ];
    }
    if (command === "list_recent_connector_calls") {
      if (!called) return [];
      return [
        {
          id: "55dad3a6-1924-4a1f-a160-96b5764c3e97",
          tool: "get_issue",
          kind: "read",
          started_at: lastUse,
          chat_id: "synthetic-chat",
          chat_title: "Check the retry fix",
          archived: true,
          harness: "claude-code",
          summary: {
            connector: "linear",
            target: "Fixture issue",
            outcome: "made",
            link: null,
            why: null,
          },
        },
      ];
    }
    throw new Error(`Unexpected command ${command}`);
  });

  renderScreen(
    <TestReads signal={signal}>
      <ChatRequestsContext.Provider
        value={{ requestChat, openRequest: null, chatRequest: null }}
      >
        <PluginsPage onOpenSourceControl={vi.fn()} />
      </ChatRequestsContext.Provider>
    </TestReads>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Linear" }));
  expect(await screen.findByText("No recent calls")).toBeTruthy();
  called = true;
  act(() => signal.change());
  expect(await screen.findByText("Read Fixture issue")).toBeTruthy();
  fails = true;
  act(() => signal.change());
  await screen.findAllByRole("alert");
  expect(screen.getByRole("heading", { name: "Linear" })).toBeTruthy();
  expect(screen.getByText("Read Fixture issue")).toBeTruthy();
  fails = false;
  called = false;
  const activity = within(
    screen.getByRole("region", { name: "Recent activity" }),
  );
  fireEvent.click(activity.getByRole("button", { name: "Retry" }));
  expect(await activity.findByText("No recent calls")).toBeTruthy();
  called = true;
  act(() => signal.change());
  fireEvent.click(
    await screen.findByRole("button", {
      name: "Open Chat Check the retry fix",
    }),
  );
  expect(requestChat).toHaveBeenCalledWith({
    kind: "open",
    chatId: "synthetic-chat",
    retention: "archived",
  });
});

test("Linear groups its sign-in choices and illustrates the sharing dialog", async () => {
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "list_plugin_connectors") {
      return [
        {
          ...linear,
          linear_sources: [
            {
              id: "linear-1",
              name: "Engineering",
              account: "Riley",
              revision: "first",
            },
          ],
        },
      ];
    }
    return [];
  });
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: "Linear" }));
  const actions = within(
    screen.getByRole("group", { name: "Linear sign-in options" }),
  );
  expect(
    actions.getByRole("button", { name: "Use another sign-in" }),
  ).toBeTruthy();
  fireEvent.click(actions.getByRole("button", { name: "Let agents use it" }));
  const dialog = within(
    screen.getByRole("dialog", { name: "Let agents use Linear" }),
  );
  expect(
    dialog.getByText("Agents will use your sign-in for tickets, Riley."),
  ).toBeTruthy();
  expect(
    dialog
      .getByTestId("connector-connection-marks")
      .getAttribute("aria-hidden"),
  ).toBe("true");
  expect(invoke).not.toHaveBeenCalledWith(
    "share_linear_source_sign_in",
    expect.anything(),
  );
});

test("sharing a saved Linear sign-in requires an explicit choice and confirmation", async () => {
  const sources = [
    {
      id: "linear-1",
      name: "Engineering",
      account: "Riley",
      revision: "first",
    },
    { id: "linear-2", name: "Design", account: "Sam", revision: "second" },
  ];
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "list_plugin_connectors")
      return [{ ...linear, linear_sources: sources }];
    if (command === "share_linear_source_sign_in")
      return {
        ...linear,
        status: "connected",
        account: { name: "Sam", details: "Design" },
      };
    return [];
  });
  const openTicketSources = vi.fn();
  render(
    <PluginsPage
      onOpenSourceControl={vi.fn()}
      onOpenTicketSources={openTicketSources}
    />,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "Connect Linear" }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Ticket sources" }));
  expect(openTicketSources).toHaveBeenCalledOnce();
  fireEvent.click(screen.getByRole("button", { name: "Let agents use it" }));
  const dialog = within(
    screen.getByRole("dialog", { name: "Let agents use Linear" }),
  );
  const share = dialog.getByRole("button", { name: "Let agents use it" });
  fireEvent.click(share);
  expect(
    vi.mocked(invoke).mock.calls.map(([command]) => command),
  ).not.toContain("share_linear_source_sign_in");
  fireEvent.keyDown(dialog.getByRole("combobox", { name: "Ticket source" }), {
    key: "Enter",
  });
  fireEvent.click(await screen.findByRole("option", { name: "Design · Sam" }));
  fireEvent.click(share);
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("share_linear_source_sign_in", {
      sourceId: "linear-2",
      revision: "second",
    }),
  );
  expect(await screen.findByText("Connected", { exact: true })).toBeTruthy();
});

const signedInNotion = {
  ...notion,
  status: "connected",
  uses_browser: true,
  account: { name: "Sample Person", details: "Sample workspace" },
};

/** The directory as the bridge lists it; a disconnect turns the row back into a plain Notion. */
function serveDirectory(
  connectors: { id: string; [field: string]: unknown }[],
) {
  let listed = connectors;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "list_plugin_connectors") return listed;
    if (command === "disconnect_plugin_connector") {
      if (args && "connectorId" in args && args.connectorId === "notion") {
        listed = listed.map((one) => (one.id === "notion" ? notion : one));
        return notion;
      }
      throw new Error("Unexpected connector");
    }
    return undefined;
  });
}

function bylineOf(name: string) {
  const row = screen.getByRole("button", { name });
  const id = row.getAttribute("aria-describedby");
  return (id && document.getElementById(id)?.textContent) ?? null;
}

test("a connected row names its workspace and when agents last used it", async () => {
  pinToday();
  serveDirectory([
    github,
    { ...signedInNotion, last_used_at: "2026-12-31T11:48:00Z" },
  ]);
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  await screen.findByRole("button", { name: "Notion" });
  expect(bylineOf("Notion")).toBe("Sample workspace · Used 12 min ago");
  expect(bylineOf("GitHub")).toBe("sample-user · Your gh login");
});

test("a connector's menu offers a Chat, the service and Disconnect, and the Chat item starts a new Chat", async () => {
  const requestChat = vi.fn();
  serveDirectory([signedInNotion]);
  const user = userEvent.setup();
  renderScreen(
    <ChatRequestsContext.Provider
      value={{ requestChat, openRequest: null, chatRequest: null }}
    >
      <PluginsPage onOpenSourceControl={vi.fn()} />
    </ChatRequestsContext.Provider>,
    { wrapper: TestReads },
  );

  const more = await screen.findByRole("button", { name: "More for Notion" });
  more.focus();
  await user.keyboard("{Enter}");
  const items = await screen.findAllByRole("menuitem");
  expect(items.map((item) => item.textContent?.trim())).toEqual([
    "Try it in a Chat",
    "Open Notion",
    "Disconnect…",
  ]);
  await user.keyboard("{Enter}");

  await waitFor(() =>
    expect(requestChat).toHaveBeenCalledExactlyOnceWith({ kind: "new" }),
  );
  expect(screen.queryByRole("alertdialog")).toBeNull();
});

test("Open Notion in a connector's menu opens the service in the browser", async () => {
  const openLink = vi
    .spyOn(workspaceClient, "openLink")
    .mockResolvedValue(undefined);
  serveDirectory([signedInNotion]);
  const user = userEvent.setup();
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  const more = await screen.findByRole("button", { name: "More for Notion" });
  more.focus();
  await user.keyboard("{Enter}");
  await user.click(
    await screen.findByRole("menuitem", { name: "Open Notion" }),
  );

  await waitFor(() =>
    expect(openLink).toHaveBeenCalledExactlyOnceWith("https://www.notion.so"),
  );
});

test("GitHub's menu has no Disconnect, because its sign-in is the GitHub CLI's", async () => {
  serveDirectory([github]);
  const user = userEvent.setup();
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  const more = await screen.findByRole("button", { name: "More for GitHub" });
  more.focus();
  await user.keyboard("{Enter}");
  const items = await screen.findAllByRole("menuitem");
  expect(items.map((item) => item.textContent?.trim())).toEqual([
    "Try it in a Chat",
    "Open GitHub",
  ]);
});

test("Disconnect… in the menu asks at the menu button, and Cancel keeps the sign-in and returns focus", async () => {
  serveDirectory([signedInNotion]);
  const user = userEvent.setup();
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  const more = await screen.findByRole("button", { name: "More for Notion" });
  more.focus();
  await user.keyboard("{Enter}");
  await screen.findByRole("menu");
  await user.keyboard("{End}{Enter}");
  const question = await screen.findByRole("alertdialog", {
    name: "Disconnect Notion?",
  });
  const cancel = within(question).getByRole("button", { name: "Cancel" });
  await waitFor(() => expect(document.activeElement).toBe(cancel));

  await user.click(cancel);
  await waitFor(() => expect(document.activeElement).toBe(more));
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(invoke).not.toHaveBeenCalledWith(
    "disconnect_plugin_connector",
    expect.anything(),
  );
  expect(bylineOf("Notion")).toBe("Sample workspace");
});

test("confirming Disconnect… signs the connector out and turns its row back into Connect", async () => {
  serveDirectory([signedInNotion]);
  const user = userEvent.setup();
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  const more = await screen.findByRole("button", { name: "More for Notion" });
  more.focus();
  await user.keyboard("{Enter}");
  await screen.findByRole("menu");
  await user.keyboard("{End}{Enter}");
  const question = await screen.findByRole("alertdialog", {
    name: "Disconnect Notion?",
  });
  await user.click(
    within(question).getByRole("button", { name: "Disconnect" }),
  );

  const connect = await screen.findByRole("button", { name: "Connect Notion" });
  await waitFor(() => expect(document.activeElement).toBe(connect));
  expect(invoke).toHaveBeenCalledWith("disconnect_plugin_connector", {
    connectorId: "notion",
  });
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(screen.queryByRole("button", { name: "More for Notion" })).toBeNull();
});

test("Try again for a plugin retries each connector that waits for it", async () => {
  const waiting = (server: string) => ({
    ...linear,
    id: `plugin:harbor:${server}`,
    name: `Harbor ${server}`,
    plugin_name: "harbor",
    plugin_display_name: "Harbor",
    server_name: server,
    status: "connected",
    account: { name: "Sample Person", details: null },
    program_stopped: true,
  });
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "list_plugin_connectors"
      ? [waiting("crm"), waiting("mail")]
      : undefined,
  );
  vi.mocked(pluginFoldersClient.list).mockResolvedValue([
    {
      folder: harborFolder,
      origin: "/fixtures/harbor",
      revision: "harbor-added",
      approval_id: "harbor-added@approved-generation",
      development: false,
      changes_pending: false,
      removal_pending: false,
    },
  ]);
  const user = userEvent.setup();
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  const connectors = within(
    await screen.findByRole("list", { name: "Connectors" }),
  );
  expect(connectors.getAllByText("Stopped with Harbor")).toHaveLength(2);
  expect(screen.getByText("Its programs keep crashing")).toBeTruthy();
  await user.click(
    screen.getByRole("button", { name: "Try again for Harbor" }),
  );

  await waitFor(() =>
    expect(
      vi
        .mocked(invoke)
        .mock.calls.filter(([command]) => command === "retry_program_connector")
        .map(([, args]) => args),
    ).toEqual([
      { connectorId: "plugin:harbor:crm" },
      { connectorId: "plugin:harbor:mail" },
    ]),
  );
});
