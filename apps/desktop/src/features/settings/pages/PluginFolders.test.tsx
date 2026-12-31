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
import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, type EventCallback } from "@tauri-apps/api/event";
import { PhysicalPosition } from "@tauri-apps/api/dpi";
import type { DragDropEvent } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { afterEach, expect, test, vi } from "vitest";
import { PluginFolderRequest } from "@/features/settings/plugins/PluginFolderRequest";
import { PluginsPage } from "./PluginsPage";

import type { ReactElement } from "react";
import type { SourceEntry } from "@/lib/api/sources";
import { read, useRead, WorkspaceReads } from "@/lib/workspace-reads";
import { deferred } from "@/lib/workspace-reads/test-support";
import { TestReads } from "@/lib/workspace-reads/testing";

function render(view: ReactElement) {
  return renderScreen(view, { wrapper: TestReads });
}

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
const { onDragDropEvent } = vi.hoisted(() => ({
  onDragDropEvent:
    vi.fn<(handler: EventCallback<DragDropEvent>) => Promise<() => void>>(),
}));
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent }),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
  vi.unstubAllGlobals();
});

const origin = "/fixtures/harbor";
const directory = {
  folder: {
    name: "harbor",
    display_name: "Harbor",
    publisher: "Harbor Software",
    version: "1.2.0",
    warnings: [],
    servers: [
      {
        name: "crm",
        type: "streamable-http",
        hosts: ["mcp.harbor.test"],
        address: "https://mcp.harbor.test/team",
        sign_in: [],
        sign_in_fields: [],
        tools: { read_customer: { kind: "read" } },
        tickets: null,
        program: null,
      },
    ],
  },
  origin,
  revision: "revision-one",
  approval_id: "revision-one@approved-generation",
};
test("canceling a pointer review returns to the development switch even when the click did not focus it", async () => {
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "list_plugin_connectors") return [];
    if (command === "list_plugin_folders")
      return [{ ...directory, development: false }];
    throw new Error(command);
  });
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: "Open Harbor" }));
  const toggle = screen.getByRole("switch", { name: "Development mode" });
  // WebKit pointer activation does not move focus to the button.
  fireEvent.click(toggle);
  const dialog = within(await screen.findByRole("dialog"));
  fireEvent.click(dialog.getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(document.activeElement === toggle).toBe(true));
  expect(toggle.getAttribute("aria-checked")).toBe("false");
});

test("the narrow plugin navigation label can shorten without losing its full name", async () => {
  vi.stubGlobal("matchMedia", (query: string) => ({
    matches: query === "(width < 768px)",
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  }));
  const name =
    "Platform Reliability and Customer Operations for the Americas and Europe";
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "list_plugin_connectors") return [];
    if (command === "list_plugin_folders")
      return [
        { ...directory, folder: { ...directory.folder, display_name: name } },
      ];
    throw new Error(`Unexpected command: ${command}`);
  });

  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: `Open ${name}` }));

  expect(screen.getByRole("heading", { name })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Back to Plugins" })).toBeTruthy();
  const navigation = screen.getByRole("button", {
    name: `${name}, Settings sections`,
  });
  // Truncate the label rather than clipping the entire button and its icons.
  expect(
    within(navigation).getByText(name).classList.contains("truncate"),
  ).toBe(true);
});

test("Brings uses the directory’s service label for a dotted plugin", async () => {
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "list_plugin_folders")
      return [
        {
          ...directory,
          folder: { ...directory.folder, name: "harbor.tools" },
          connectors: {
            crm: { id: "plugin:harbor-tools:crm", name: "Harbor CRM" },
          },
        },
      ];
    if (command === "list_plugin_connectors")
      throw { code: "failed", message: "Fixture unavailable" };
    throw new Error(`Unexpected command: ${command}`);
  });
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  const brings = within(await screen.findByRole("group", { name: "Brings" }));
  expect(brings.getByText("Harbor CRM")).toBeTruthy();
});

const connectorId = "plugin:harbor:crm";
const connector = {
  id: connectorId,
  name: "Harbor CRM",
  description: "Look up customers",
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

const program = {
  command: "node",
  args: ["server.mjs"],
  cwd: null,
  downloads_code: false,
};
const pairedFolder = {
  ...directory,
  folder: {
    ...directory.folder,
    servers: directory.folder.servers.map((server) => ({
      ...server,
      type: "stdio",
      program,
      tickets: { id: "harbor-jobs", place: "Job" },
    })),
  },
  connectors: { crm: { id: connectorId, name: connector.name } },
};
const savedSource = {
  id: "harbor-jobs-2",
  provider: "harbor-jobs",
  name: "Harbor jobs",
  config: {},
  account: "Harbor test account",
  saved_at: "2026-12-29T08:00:00Z",
};
const pairedSource: SourceEntry = {
  source: {
    provider: "harbor-jobs",
    name: "Harbor",
    contract_version: 2,
    capabilities: ["discover", "fetch"],
    schema: { fields: [] },
  },
  saved: savedSource,
  plugin_name: directory.folder.display_name,
  plugin_approval_revision: directory.approval_id,
};

function mockPairedFolder(
  availableConnector: typeof connector & {
    program: typeof program;
    program_stopped?: boolean;
  } = { ...connector, program },
) {
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "list_plugin_folders":
        return [pairedFolder];
      case "list_plugin_connectors":
        return [availableConnector];
      case "list_connector_tool_settings":
      case "list_recent_connector_calls":
        return [];
      default:
        throw new Error(`Unexpected command: ${command}`);
    }
  });
}

test("a paused program and its independently connected saved source open from the installed plugin", async () => {
  mockPairedFolder({
    ...connector,
    program,
    status: "connected",
    program_stopped: true,
  });
  const user = userEvent.setup();
  const onOpenSavedSource = vi.fn();
  render(
    <PluginsPage
      onOpenSourceControl={vi.fn()}
      sources={[pairedSource]}
      onOpenSavedSource={onOpenSavedSource}
    />,
  );
  await user.click(await screen.findByRole("button", { name: "Open Harbor" }));
  const brings = screen.getByRole("region", { name: "What it brings" });
  expect(within(brings).getByText("Stopped")).toBeTruthy();
  expect(within(brings).getByText("Connected")).toBeTruthy();
  const connectorLink = within(brings).getByRole("button", {
    name: "Open Harbor CRM",
  });
  connectorLink.focus();
  await user.keyboard("{Enter}");
  expect(
    await screen.findByRole("heading", { level: 1, name: /Harbor CRM/ }),
  ).toBeTruthy();
  await user.click(
    screen.getByRole("button", { name: "Open Harbor jobs in Ticket sources" }),
  );
  expect(onOpenSavedSource).toHaveBeenLastCalledWith("source-harbor-jobs-2");
  await user.keyboard("{Escape}");
  await waitFor(() => expect(document.activeElement).toBe(connectorLink));
  await user.click(
    within(brings).getByRole("button", {
      name: "Open Harbor jobs in Ticket sources",
    }),
  );
  expect(onOpenSavedSource.mock.calls).toEqual([
    ["source-harbor-jobs-2"],
    ["source-harbor-jobs-2"],
  ]);
  expect(
    vi
      .mocked(invoke)
      .mock.calls.every(([command]) => command.startsWith("list_")),
  ).toBe(true);
});

test.each([
  ["a missing catalog", []],
  ["an unsaved source", [{ ...pairedSource, saved: null }]],
  [
    "a different provider",
    [
      {
        ...pairedSource,
        source: { ...pairedSource.source, provider: "stray" },
      },
    ],
  ],
  [
    "a different approval",
    [
      {
        ...pairedSource,
        plugin_approval_revision: "other-revision@installation",
      },
    ],
  ],
  [
    "the previous installation of the same revision",
    [
      {
        ...pairedSource,
        plugin_approval_revision: `${directory.revision}@previous-generation`,
      },
    ],
  ],
  [
    "two saved connections",
    [
      pairedSource,
      { ...pairedSource, saved: { ...savedSource, id: "harbor-jobs-3" } },
    ],
  ],
] satisfies [string, SourceEntry[]][])(
  "a disconnected paired connector still opens with %s, without a source shortcut",
  async (_case, sources) => {
    mockPairedFolder();
    const onOpenSavedSource = vi.fn();
    render(
      <PluginsPage
        onOpenSourceControl={vi.fn()}
        sources={sources}
        onOpenSavedSource={onOpenSavedSource}
      />,
    );
    fireEvent.click(await screen.findByRole("button", { name: "Open Harbor" }));
    const brings = screen.getByRole("region", { name: "What it brings" });
    expect(within(brings).getByText("Disconnected")).toBeTruthy();
    expect(
      within(brings).queryByRole("button", { name: /in Ticket sources/ }),
    ).toBeNull();
    fireEvent.click(
      within(brings).getByRole("button", { name: "Open Harbor CRM" }),
    );
    expect(
      screen.getByRole("heading", { level: 1, name: /Harbor CRM/ }),
    ).toBeTruthy();
    expect(screen.getByRole("button", { name: "Connect" })).toBeTruthy();
    expect(
      screen.queryByRole("button", { name: /in Ticket sources/ }),
    ).toBeNull();
    expect(onOpenSavedSource).not.toHaveBeenCalled();
    expect(
      vi
        .mocked(invoke)
        .mock.calls.every(([command]) => command.startsWith("list_")),
    ).toBe(true);
  },
);

test.each([false, true])(
  "canceling a folder picker restores focus with an existing review: %s",
  async (withReview) => {
    const user = userEvent.setup();
    const picker = deferred<string | null>();
    if (withReview) vi.mocked(open).mockResolvedValueOnce(origin);
    vi.mocked(open).mockReturnValueOnce(picker.promise);
    vi.mocked(invoke).mockImplementation(async (command) => {
      switch (command) {
        case "list_plugin_connectors":
        case "list_plugin_folders":
          return [];
        case "plugin_folder_prepare":
          return { ...directory, id: "preview-one" };
        case "plugin_folder_cancel":
          return undefined;
        default:
          throw new Error(command);
      }
    });

    render(<PluginsPage onOpenSourceControl={vi.fn()} />);
    const opener = await screen.findByRole("button", {
      name: "Choose folder…",
    });
    opener.focus();
    await user.keyboard("{Enter}");

    const dialog = await screen.findByRole("dialog", {
      name: withReview ? "Add Harbor?" : "Add a plugin",
    });
    const chooser = within(dialog).getByRole("button", {
      name: withReview ? "Choose another…" : "Choose folder…",
    });
    if (withReview) {
      chooser.focus();
      await user.keyboard("{Enter}");
    }
    await waitFor(() => expect(open).toHaveBeenCalledTimes(withReview ? 2 : 1));

    // The native picker can leave the web view on a non-actionable target.
    dialog.focus();
    await act(async () => picker.resolve(null));

    expect(document.activeElement).toBe(chooser);
    if (withReview) {
      expect(within(dialog).getByText(/Harbor Software/)).toBeTruthy();
    }
    expect(invoke).not.toHaveBeenCalledWith(
      "plugin_folder_cancel",
      expect.anything(),
    );

    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await waitFor(() => expect(document.activeElement).toBe(opener));
  },
);

const bundle = {
  ...directory,
  origin: "/downloads/harbor.ticketd-plugin",
  bundle: true,
};

test("choosing a bundle shows what will be installed before explicit approval", async () => {
  let added = false;
  vi.mocked(open).mockResolvedValue(bundle.origin);
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "list_plugin_connectors":
        return [];
      case "list_plugin_folders":
        return added ? [bundle] : [];
      case "plugin_folder_prepare":
        return { ...bundle, id: "bundle-review" };
      case "plugin_folder_approve":
        added = true;
        return bundle;
      default:
        throw new Error(command);
    }
  });

  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  fireEvent.click(
    await screen.findByRole("button", { name: "Choose bundle…" }),
  );
  const review = within(
    await screen.findByRole("dialog", { name: "Add Harbor?" }),
  );
  expect(open).toHaveBeenCalledWith(
    expect.objectContaining({
      directory: false,
      multiple: false,
      filters: [
        expect.objectContaining({ extensions: ["ticketd-plugin", "zip"] }),
      ],
    }),
  );
  expect(invoke).toHaveBeenCalledWith("plugin_folder_prepare", {
    folder: bundle.origin,
  });
  expect(review.getByText(/Harbor Software/)).toBeTruthy();
  expect(review.getByText("Read customer")).toBeTruthy();
  expect(review.getByText(bundle.origin)).toBeTruthy();
  expect(review.queryByText(/folder/i)).toBeNull();
  expect(added).toBe(false);
  fireEvent.click(review.getByRole("button", { name: "Add plugin" }));
  expect(
    await screen.findByRole("button", { name: "Open Harbor" }),
  ).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("plugin_folder_approve", {
    id: "bundle-review",
  });
});

test.each(["Add plugin", "Open Harbor"])(
  "a bundle selected via %s shows the changes before approval",
  async (entry) => {
    let approved = false;
    const replacement = {
      ...bundle,
      origin: "/downloads/harbor-v2.zip",
      folder: { ...directory.folder, version: "2.0" },
      revision: "revision-two",
      approval_id: "revision-two@next-generation",
    };
    vi.mocked(open).mockResolvedValue(replacement.origin);
    vi.mocked(invoke).mockImplementation(async (command) => {
      switch (command) {
        case "list_plugin_connectors":
          return [];
        case "list_plugin_folders":
          return [approved ? replacement : bundle];
        case "plugin_folder_prepare":
          return {
            ...replacement,
            id: "bundle-update",
            update: {
              previous: {
                display_name: "Harbor",
                publisher: "Harbor Software",
                version: "1.2.0",
              },
              changed_files: 3,
              servers: [
                {
                  name: "crm",
                  new_tools: [],
                  changed_tools: ["read_customer"],
                  removed_tools: [],
                  added_hosts: ["new.harbor.test"],
                  removed_hosts: [],
                  command: null,
                },
              ],
            },
          };
        case "plugin_folder_approve":
          approved = true;
          return replacement;
        default:
          throw new Error(command);
      }
    });

    render(<PluginsPage onOpenSourceControl={vi.fn()} />);
    fireEvent.click(await screen.findByRole("button", { name: entry }));
    if (entry === "Open Harbor") {
      expect(
        screen.queryByRole("switch", { name: "Development mode" }),
      ).toBeNull();
      expect(screen.queryByRole("button", { name: "Open folder" })).toBeNull();
    }
    fireEvent.click(screen.getByRole("button", { name: "Choose bundle…" }));
    const review = within(
      await screen.findByRole("dialog", {
        name: "Approve the changes to Harbor?",
      }),
    );
    expect(invoke).toHaveBeenCalledWith("plugin_folder_prepare", {
      folder: replacement.origin,
    });
    const changes = within(
      review.getByRole("region", { name: "What changed" }),
    );
    expect(changes.getByText("3 files")).toBeTruthy();
    const tool = within(changes.getByText("Read customer").closest("li")!);
    expect(tool.getByText("Changed")).toBeTruthy();
    expect(tool.getByText("Reads. Starts blocked.")).toBeTruthy();
    const host = within(changes.getByText("new.harbor.test").closest("li")!);
    expect(host.getByText("New")).toBeTruthy();
    expect(
      review.getByText("Harbor Software · Version 1.2.0 to 2.0"),
    ).toBeTruthy();
    expect(review.queryByText("Reconnect after approval")).toBeNull();
    expect(review.queryByText(/Nothing starts before/)).toBeNull();
    expect(approved).toBe(false);
    fireEvent.click(review.getByRole("button", { name: "Approve changes" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(invoke).toHaveBeenCalledWith("plugin_folder_approve", {
      id: "bundle-update",
    });
    if (entry === "Add plugin") {
      fireEvent.click(
        await screen.findByRole("button", { name: "Open Harbor" }),
      );
    }
    expect(await screen.findByText(/Version 2.0/)).toBeTruthy();
  },
);

test.each([
  ["linked folder", "endpoint path"],
  ["linked folder", "sign-in fields"],
  ["linked folder", "the last sign-in field"],
  ["bundle", "endpoint path"],
  ["bundle", "sign-in fields"],
  ["bundle", "the last sign-in field"],
])(
  "a %s update shows what needs to reconnect after changing %s",
  async (source, change) => {
    const linked = source === "linked folder";
    const changingFields = change === "sign-in fields";
    const removingField = change === "the last sign-in field";
    const [crm] = directory.folder.servers;
    if (!crm) throw new Error("Expected the CRM server fixture");
    const address =
      change === "endpoint path"
        ? "https://mcp.harbor.test/new-team"
        : crm.address;
    const accessToken = {
      key: "api_token",
      title: "Access token",
      secret: true,
      help: null,
    };
    const fields = changingFields ? [accessToken] : [];
    const search = {
      ...crm,
      name: "search",
      address: "https://mcp.harbor.test/search",
    };
    const installed = {
      ...(linked ? directory : bundle),
      folder: {
        ...directory.folder,
        servers: [
          removingField
            ? {
                ...crm,
                sign_in: [accessToken.key],
                sign_in_fields: [accessToken],
              }
            : crm,
          search,
        ],
      },
      changes_pending: linked,
    };
    const candidate = {
      ...installed.folder,
      servers: [
        {
          ...crm,
          address,
          sign_in: fields.map(({ key }) => key),
          sign_in_fields: fields,
        },
        search,
      ],
    };
    const serverChanges = {
      new_tools: [],
      changed_tools: [],
      removed_tools: [],
      added_hosts: [],
      removed_hosts: [],
      command: null,
    };
    const changes = {
      changed_files: 1,
      servers: [
        { ...serverChanges, name: "crm", reconnect: true },
        { ...serverChanges, name: "search", new_tools: ["search_projects"] },
      ],
    };
    const origin = "/downloads/harbor-v2.zip";
    vi.mocked(open).mockResolvedValue(origin);
    vi.mocked(invoke).mockImplementation(async (command) => {
      switch (command) {
        case "list_plugin_connectors":
          return [];
        case "list_plugin_folders":
          return [installed];
        case "plugin_folder_prepare_update":
          return {
            id: "reconnect-review",
            approval_id: "revision-two@next-generation",
            folder: candidate,
            changes,
          };
        case "plugin_folder_prepare":
          return {
            id: "reconnect-review",
            approval_id: "revision-two@next-generation",
            folder: candidate,
            update: changes,
            origin,
            bundle: true,
          };
        case "plugin_folder_cancel":
          return null;
        default:
          throw new Error(command);
      }
    });

    render(<PluginsPage onOpenSourceControl={vi.fn()} />);
    fireEvent.click(await screen.findByRole("button", { name: "Open Harbor" }));
    fireEvent.click(
      screen.getByRole("button", {
        name: linked ? "Review changes…" : "Choose bundle…",
      }),
    );
    const review = within(
      await screen.findByRole("dialog", {
        name: "Approve the changes to Harbor?",
      }),
    );
    const updated = within(
      review.getByRole("region", { name: "What changed" }),
    );
    const reconnect = updated.getByText("Reconnect after approval");
    const affectedRow = reconnect.closest("li");
    if (!affectedRow)
      throw new Error("Expected the reconnect notice in a service row");
    const affected = within(affectedRow);
    expect(affected.getByText("crm")).toBeTruthy();
    expect(affected.getByText(address)).toBeTruthy();
    expect(updated.getAllByText("Reconnect after approval")).toHaveLength(1);
    const added = within(updated.getByText("Search projects").closest("li")!);
    expect(added.getByText("Tool · search")).toBeTruthy();
    expect(added.getByText("Counts as a change. Starts blocked.")).toBeTruthy();
    if (changingFields) {
      expect(affected.getByText("Asks for Access token (secret)")).toBeTruthy();
      expect(review.queryByText("api_token")).toBeNull();
    } else if (removingField) {
      expect(affected.getByText("No sign-in fields")).toBeTruthy();
      expect(review.queryByText(/Access token/)).toBeNull();
    } else {
      expect(review.queryByText(crm.address)).toBeNull();
    }
    expect(review.queryByRole("textbox")).toBeNull();
    fireEvent.click(review.getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(invoke).toHaveBeenCalledWith("plugin_folder_cancel", {
      id: "reconnect-review",
    });
    expect(invoke).not.toHaveBeenCalledWith(
      "plugin_folder_approve",
      expect.anything(),
    );
  },
);

test("a new service in a linked update shows its destination and sign-in fields", async () => {
  const [crm] = directory.folder.servers;
  if (!crm) throw new Error("Expected the CRM server fixture");
  const reports = {
    ...crm,
    name: "reports",
    address: "https://mcp.harbor.test/reports",
    sign_in: ["api_token"],
    sign_in_fields: [
      { key: "api_token", title: "Reports key", secret: true, help: null },
    ],
    tools: {},
  };
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "list_plugin_connectors":
        return [];
      case "list_plugin_folders":
        return [{ ...directory, changes_pending: true }];
      case "plugin_folder_prepare_update":
        return {
          id: "new-service-review",
          approval_id: "revision-two@next-generation",
          folder: { ...directory.folder, servers: [crm, reports] },
          changes: {
            changed_files: 1,
            servers: [
              {
                name: "reports",
                new_tools: [],
                changed_tools: [],
                removed_tools: [],
                added_hosts: reports.hosts,
                removed_hosts: [],
                command: null,
              },
            ],
          },
        };
      default:
        throw new Error(command);
    }
  });

  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: "Open Harbor" }));
  fireEvent.click(screen.getByRole("button", { name: "Review changes…" }));
  const review = within(
    await screen.findByRole("dialog", {
      name: "Approve the changes to Harbor?",
    }),
  );
  expect(review.getByText(reports.address)).toBeTruthy();
  expect(review.getByText("Asks for Reports key (secret)")).toBeTruthy();
  expect(review.queryByText(crm.address)).toBeNull();
  expect(review.queryByText("Reconnect after approval")).toBeNull();
});

test.each(["folder", "bundle"])(
  "an installed %s with a newly reserved name offers removal in place of updates",
  async (source) => {
    const installed = {
      ...(source === "bundle" ? bundle : directory),
      changes_pending: true,
      name_reserved: true,
    };
    vi.mocked(invoke).mockImplementation(async (command) => {
      switch (command) {
        case "list_plugin_connectors":
          return [];
        case "list_plugin_folders":
          return [installed];
        case "plugin_folder_preview_removal":
          return {
            name: "harbor",
            approval: "approval-one",
            agents: [],
            tickets: 0,
          };
        default:
          throw new Error(command);
      }
    });
    render(<PluginsPage onOpenSourceControl={vi.fn()} />);
    const opener = await screen.findByRole("button", { name: "Open Harbor" });
    expect(screen.getByText("Its name is reserved")).toBeTruthy();
    fireEvent.click(opener);
    expect(screen.getByText(/plugin name is now reserved/i)).toBeTruthy();
    expect(
      screen.queryByRole("button", {
        name: /Review changes|Choose bundle|Open folder/,
      }),
    ).toBeNull();
    expect(
      screen.queryByRole("switch", { name: "Development mode" }),
    ).toBeNull();
    expect(screen.queryByText(/Choose a new bundle to update/)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Remove plugin…" }));
    expect(
      await screen.findByRole("dialog", { name: "Remove Harbor?" }),
    ).toBeTruthy();
    expect(invoke).toHaveBeenCalledWith("plugin_folder_preview_removal", {
      name: "harbor",
    });
  },
);

test("opening a renamed bundle shows the installed identity and requested sign-in fields before replacement", async () => {
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  vi.mocked(listen).mockResolvedValue(vi.fn());
  const path = "/downloads/new-name.ticketd-plugin";
  const requests = [path];
  const fields = [
    { key: "team_id", title: "Team", secret: false, help: null },
    { key: "api_token", title: "Access token", secret: true, help: null },
  ];
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "take_plugin_folder_request":
        return requests.shift() ?? null;
      case "plugin_folder_prepare":
        return {
          ...bundle,
          id: "external-update",
          origin: path,
          folder: {
            ...bundle.folder,
            display_name: "New Harbor",
            publisher: "New Publisher",
            version: "2.0",
            servers: [
              {
                ...bundle.folder.servers[0],
                sign_in: fields.map((field) => field.key),
                sign_in_fields: fields,
              },
            ],
          },
          update: {
            changed_files: 1,
            servers: [],
            previous: {
              display_name: "Harbor",
              publisher: "Harbor Software",
              version: "1.2.0",
            },
          },
        };
      case "plugin_folder_cancel":
        return null;
      default:
        throw new Error(command);
    }
  });
  render(<PluginFolderRequest onAdded={vi.fn()} />);
  const review = within(
    await screen.findByRole("dialog", { name: /Approve the changes/ }),
  );
  expect(invoke).toHaveBeenCalledWith("plugin_folder_prepare", {
    folder: path,
  });
  expect(
    review.getByRole("heading", { name: "Approve the changes to Harbor?" }),
  ).toBeTruthy();
  expect(review.getByText("Now called New Harbor")).toBeTruthy();
  expect(review.getByText("It was Harbor")).toBeTruthy();
  expect(review.getByText("Now by New Publisher")).toBeTruthy();
  expect(review.getByText("It was by Harbor Software")).toBeTruthy();
  expect(review.getByText("New Publisher · Version 1.2.0 to 2.0")).toBeTruthy();
  const requested = within(
    review.getByRole("list", { name: "Sign-in fields for crm" }),
  );
  expect(requested.getByText("Team")).toBeTruthy();
  expect(requested.getByText("Access token · Secret")).toBeTruthy();
  expect(review.queryByText("api_token")).toBeNull();
  expect(review.queryByRole("textbox")).toBeNull();
  fireEvent.click(review.getByRole("button", { name: "Cancel" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("plugin_folder_cancel", {
      id: "external-update",
    }),
  );
  expect(invoke).not.toHaveBeenCalledWith(
    "plugin_folder_approve",
    expect.anything(),
  );
});

test("restoring a stopped bundle rejects another plugin and never reads the old download", async () => {
  const wrongFile = "/downloads/postbox.zip";
  vi.mocked(open).mockResolvedValue(wrongFile);
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "list_plugin_connectors":
        return [];
      case "list_plugin_folders":
        return [{ ...bundle, changes_pending: true }];
      case "plugin_folder_prepare":
        return {
          ...bundle,
          id: "wrong-plugin",
          origin: wrongFile,
          folder: {
            ...bundle.folder,
            name: "postbox",
            display_name: "Postbox",
          },
          update: { changed_files: 1, servers: [] },
        };
      case "plugin_folder_cancel":
        return null;
      default:
        throw new Error(command);
    }
  });
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: "Open Harbor" }));
  const choose = screen.getByRole("button", { name: "Choose bundle…" });
  fireEvent.click(choose);
  const dialog = within(await screen.findByRole("dialog"));
  await dialog.findByText("Choose a bundle for Harbor.");
  expect(invoke).toHaveBeenCalledWith("plugin_folder_cancel", {
    id: "wrong-plugin",
  });
  expect(invoke).not.toHaveBeenCalledWith("plugin_folder_prepare", {
    folder: bundle.origin,
  });
  expect(dialog.queryByRole("button", { name: "Approve changes" })).toBeNull();
  fireEvent.click(dialog.getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(document.activeElement).toBe(choose));
});

test("choosing a folder discloses its publisher, address and tools before approval, then requires explicit Connect", async () => {
  let added = false;
  let connected = false;
  vi.mocked(open).mockResolvedValue(origin);
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "list_plugin_connectors":
        return added
          ? [{ ...connector, status: connected ? "connected" : "disconnected" }]
          : [];
      case "list_plugin_folders":
        return added ? [directory] : [];
      case "plugin_folder_prepare":
        return { ...directory, id: "preview-one" };
      case "plugin_folder_approve":
        added = true;
        return directory;
      case "connect_folder_connector":
        connected = true;
        return { ...connector, status: "connected" };
      case "disconnect_plugin_connector":
        connected = false;
        return connector;
      case "list_connector_tool_settings":
      case "list_recent_connector_calls":
        return [];
      default:
        throw new Error(command);
    }
  });

  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  fireEvent.click(
    await screen.findByRole("button", { name: "Choose folder…" }),
  );
  const review = within(
    await screen.findByRole("dialog", { name: "Add Harbor?" }),
  );
  expect(review.getByText(/Harbor Software/)).toBeTruthy();
  expect(open).toHaveBeenCalledWith(
    expect.objectContaining({ directory: true }),
  );
  expect(review.getByText("https://mcp.harbor.test/team")).toBeTruthy();
  expect(review.getByText("Read customer")).toBeTruthy();
  await waitFor(() =>
    expect(document.activeElement).toBe(
      review.getByRole("button", { name: "Cancel" }),
    ),
  );
  expect(invoke).toHaveBeenCalledWith("plugin_folder_prepare", {
    folder: origin,
  });
  expect(invoke).not.toHaveBeenCalledWith(
    "plugin_folder_approve",
    expect.anything(),
  );
  fireEvent.click(review.getByRole("button", { name: "Add plugin" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("plugin_folder_approve", {
      id: "preview-one",
    }),
  );
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  const connect = await screen.findByRole("button", {
    name: "Connect Harbor CRM",
  });
  expect(invoke).not.toHaveBeenCalledWith(
    "connect_folder_connector",
    expect.anything(),
  );
  fireEvent.click(connect);
  const signIn = within(
    screen.getByRole("dialog", { name: "Connect Harbor CRM" }),
  );
  fireEvent.click(signIn.getByRole("button", { name: "Connect" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("connect_folder_connector", {
      connectorId,
      values: {},
    }),
  );
  expect(await screen.findByText("Comes with")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Disconnect…" }));
  const disconnect = within(
    screen.getByRole("alertdialog", { name: "Disconnect Harbor CRM?" }),
  );
  fireEvent.click(disconnect.getByRole("button", { name: "Disconnect" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("disconnect_plugin_connector", {
      connectorId,
    }),
  );
  expect(
    await screen.findByRole("button", { name: "Connect Harbor CRM" }),
  ).toBeTruthy();
});

test.each(["no sign-in", "an API key"])(
  "Add and Connect explain program access and conditional key risk with %s",
  async (signInMethod) => {
    const usesKey = signInMethod === "an API key";
    const fields = usesKey
      ? [{ key: "api_key", title: "Harbor API key", help: null, secret: true }]
      : [];
    const program = {
      command: "npx",
      args: ["-y", "harbor-mcp@1.2.0"],
      cwd: origin,
      downloads_code: true,
    };
    const programDirectory = {
      ...directory,
      folder: {
        ...directory.folder,
        servers: [
          {
            ...directory.folder.servers[0],
            type: "stdio",
            address: null,
            sign_in: fields.map((field) => field.key),
            sign_in_fields: fields,
            program,
          },
        ],
      },
    };
    const programConnector = {
      ...connector,
      sign_in: usesKey ? "api_key" : "none_required",
      sign_in_fields: fields,
      program,
    };
    let added = false;
    vi.mocked(open).mockResolvedValue(origin);
    vi.mocked(invoke).mockImplementation(async (command) => {
      switch (command) {
        case "list_plugin_connectors":
          return added ? [programConnector] : [];
        case "list_plugin_folders":
          return added ? [programDirectory] : [];
        case "plugin_folder_prepare":
          return { ...programDirectory, id: "preview-program" };
        case "plugin_folder_approve":
          added = true;
          return programDirectory;
        case "list_program_source_sign_ins":
          return [];
        default:
          throw new Error(command);
      }
    });

    render(<PluginsPage onOpenSourceControl={vi.fn()} />);
    fireEvent.click(
      await screen.findByRole("button", { name: "Choose folder…" }),
    );
    const review = within(
      await screen.findByRole("dialog", { name: "Add Harbor?" }),
    );
    expect(
      review.getByText(
        /This is a program\. It runs on this computer as you, with access to your files and the network/,
      ),
    ).toBeTruthy();
    expect(
      review.getByText(
        usesKey
          ? /An agent that runs commands could read its key/
          : /If it uses a key, an agent that runs commands could read it/,
      ),
    ).toBeTruthy();
    expect(
      review.getByText(/Its command downloads the code, so ticketd can’t show/),
    ).toBeTruthy();
    expect(review.getByText("From npm, when it starts")).toBeTruthy();
    if (usesKey)
      expect(review.getByText("Harbor API key · Secret")).toBeTruthy();
    else expect(review.queryByText(/Sign-in fields/)).toBeNull();
    fireEvent.click(review.getByRole("button", { name: "Add plugin" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

    fireEvent.click(
      await screen.findByRole("button", { name: "Connect Harbor CRM" }),
    );
    const signIn = within(
      screen.getByRole("dialog", { name: "Connect Harbor CRM" }),
    );
    expect(
      signIn.getByText(
        /This is a program\. It runs on this computer as you, with access to your files and the network/,
      ),
    ).toBeTruthy();
    expect(
      signIn.getByText(/an agent that runs commands could read it/i),
    ).toBeTruthy();
    expect(signIn.getByText(/Its command downloads the code/)).toBeTruthy();
    if (usesKey) {
      expect(signIn.getByLabelText("Harbor API key")).toBeTruthy();
    } else {
      expect(signIn.getByText(/No sign-in is required/)).toBeTruthy();
    }
  },
);

test.each(["/fixtures/archive", "/fixtures/archive.zip"])(
  "dropping %s on installed plugins opens its review",
  async (nextFolder) => {
    vi.stubGlobal("__TAURI_INTERNALS__", {});
    onDragDropEvent.mockResolvedValue(() => undefined);
    vi.mocked(invoke).mockImplementation(async (command) => {
      switch (command) {
        case "list_plugin_connectors":
          return [connector];
        case "list_plugin_folders":
          return [directory];
        case "plugin_folder_prepare":
          return {
            ...directory,
            id: "archive-preview",
            origin: nextFolder,
            bundle: nextFolder.endsWith(".zip"),
            folder: { ...directory.folder, display_name: "Archive" },
          };
        case "plugin_folder_cancel":
          return null;
        default:
          throw new Error(command);
      }
    });

    render(<PluginsPage onOpenSourceControl={vi.fn()} />);
    const installed = await screen.findByRole("list", { name: "Your plugins" });
    installed.getBoundingClientRect = () => new DOMRect(0, 0, 300, 64);
    await waitFor(() => expect(onDragDropEvent).toHaveBeenCalledOnce());
    const [drop] = onDragDropEvent.mock.calls[0] ?? [];
    if (!drop) throw new Error("Expected the native drop handler");
    drop({
      event: "tauri://drag-drop",
      id: 1,
      payload: {
        type: "drop",
        paths: [nextFolder],
        position: new PhysicalPosition(30, 30),
      },
    });

    const review = within(
      await screen.findByRole("dialog", { name: "Add Archive?" }),
    );
    expect(invoke).toHaveBeenCalledWith("plugin_folder_prepare", {
      folder: nextFolder,
    });
    fireEvent.click(review.getByRole("button", { name: "Cancel" }));
    await waitFor(() =>
      expect(document.activeElement).toBe(
        screen.getByRole("button", { name: "Add plugin" }),
      ),
    );
  },
);

test("a queued CLI request shows program facts and cancels without approving", async () => {
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  vi.mocked(listen).mockResolvedValue(vi.fn());
  const requests = ["/fixtures/postbox", "/fixtures/archive"];
  const folder = {
    ...directory.folder,
    name: "postbox",
    display_name: "Postbox",
    warnings: ['Skipped skill "demo-skill". ticketd does not use it.'],
    servers: [
      {
        ...directory.folder.servers[0],
        name: "postbox",
        type: "stdio",
        address: null,
        tools: {},
        program: {
          command: "npx",
          args: ["-y", "postbox-mcp@1.0", "one argument"],
          cwd: "/fixtures/postbox workspace",
          downloads_code: true,
        },
      },
    ],
  };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    switch (command) {
      case "take_plugin_folder_request":
        expect(listen).toHaveBeenCalledWith(
          "plugin-folder-request",
          expect.any(Function),
        );
        return requests.shift() ?? null;
      case "plugin_folder_prepare":
        return "folder" in (args ?? {}) &&
          (args as { folder: string }).folder === "/fixtures/archive"
          ? {
              id: "archive-preview",
              approval_id: "archive-revision@staged-generation",
              origin: "/fixtures/archive",
              folder: { ...folder, display_name: "Archive" },
            }
          : {
              id: "cli-preview",
              approval_id: "postbox-revision@staged-generation",
              origin: "/fixtures/postbox",
              folder,
            };
      case "plugin_folder_cancel":
        return null;
      default:
        throw new Error(command);
    }
  });

  const onAdded = vi.fn();
  const command = render(<PluginFolderRequest paused onAdded={onAdded} />);
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("take_plugin_folder_request"),
  );
  expect(invoke).not.toHaveBeenCalledWith(
    "plugin_folder_prepare",
    expect.anything(),
  );
  command.rerender(<PluginFolderRequest onAdded={onAdded} />);
  const review = within(
    await screen.findByRole("dialog", { name: "Add Postbox?" }),
  );
  expect(
    review.getByText(/This request came from outside ticketd/),
  ).toBeTruthy();
  expect(
    review.getByText(/with access to your files and the network/),
  ).toBeTruthy();
  expect(review.getByText(/Its command downloads the code/)).toBeTruthy();
  expect(
    review.getByText('"npx" "-y" "postbox-mcp@1.0" "one argument"'),
  ).toBeTruthy();
  expect(review.getByText("/fixtures/postbox workspace")).toBeTruthy();
  const left = within(review.getByRole("region", { name: "Left out" }));
  expect(left.getByText("demo-skill")).toBeTruthy();
  expect(
    left.getByText("ticketd doesn’t use skills from a plugin"),
  ).toBeTruthy();
  fireEvent.click(review.getByRole("button", { name: "Cancel" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("plugin_folder_cancel", {
      id: "cli-preview",
    }),
  );
  const second = within(
    await screen.findByRole("dialog", { name: "Add Archive?" }),
  );
  fireEvent.click(second.getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(invoke).not.toHaveBeenCalledWith(
    "plugin_folder_approve",
    expect.anything(),
  );
  expect(onAdded).not.toHaveBeenCalled();
});

test.each([
  {
    refusal: {
      code: "plugin_already_added",
      message:
        "Sentry already uses this folder, and nothing changed. Open it in Plugins to review changes to its files.",
    },
    title: "This plugin is already added",
    sentence: /^Sentry already uses this folder, and nothing changed\./,
  },
  {
    refusal: {
      code: "rejected",
      message: "plugin.json: expected value at line 1 column 1",
    },
    title: "Couldn't read the plugin",
    sentence: "Nothing was added. Open Details to see why.",
  },
])(
  "a requested folder that can’t be added says $title",
  async ({ refusal, title, sentence }) => {
    vi.stubGlobal("__TAURI_INTERNALS__", {});
    vi.mocked(listen).mockResolvedValue(vi.fn());
    const requests = ["/fixtures/sentry"];
    vi.mocked(invoke).mockImplementation(async (command) => {
      if (command === "take_plugin_folder_request")
        return requests.shift() ?? null;
      if (command === "plugin_folder_prepare") throw refusal;
      throw new Error(command);
    });

    const onAdded = vi.fn();
    render(<PluginFolderRequest onAdded={onAdded} />);
    const dialog = within(
      await screen.findByRole("dialog", { name: "Add a plugin" }),
    );
    // The compact alert ends its title with a full stop.
    expect(await dialog.findByText(`${title}.`)).toBeTruthy();
    expect(dialog.getByText(sentence)).toBeTruthy();
    expect(dialog.queryByText(/result couldn't be confirmed/i)).toBeNull();
    fireEvent.click(dialog.getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(onAdded).not.toHaveBeenCalled();
    expect(invoke).not.toHaveBeenCalledWith(
      "plugin_folder_approve",
      expect.anything(),
    );
  },
);

test("search leaves Retry available and reveals a plugin added from empty results", async () => {
  const user = userEvent.setup();
  let loaded = false;
  let installed = false;
  vi.mocked(open).mockResolvedValue(origin);
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "list_plugin_connectors":
        return Array.from({ length: 9 }, (_, i) => ({
          ...connector,
          id: `plugin:office:mail-${i}`,
          name: `Office ${i}`,
        }));
      case "list_plugin_folders":
        if (!loaded) {
          loaded = true;
          throw { code: "offline", message: "Could not load plugins" };
        }
        return installed ? [directory] : [];
      case "plugin_folder_prepare":
        return { ...directory, id: "preview-one" };
      case "plugin_folder_approve":
        installed = true;
        return directory;
      default:
        throw new Error(command);
    }
  });
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  const search = await screen.findByRole<HTMLInputElement>("searchbox");
  const retry = await screen.findByRole("button", { name: /Retry|Try again/ });
  fireEvent.change(search, { target: { value: "Missing" } });
  expect(retry.isConnected).toBe(true);
  await user.click(retry);
  await user.click(await screen.findByRole("button", { name: "Add plugin" }));
  await user.keyboard("{Escape}");
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(search.value).toBe("Missing");
  await user.click(screen.getByRole("button", { name: "Add plugin" }));
  const dialog = within(await screen.findByRole("dialog"));
  await user.click(dialog.getByRole("button", { name: /Choose folder/ }));
  const review = within(
    await screen.findByRole("dialog", { name: "Add Harbor?" }),
  );
  await user.click(review.getByRole("button", { name: "Add plugin" }));
  expect(
    await screen.findByRole("button", { name: "Open Harbor" }),
  ).toBeTruthy();
  expect(search.value).toBe("");
});

test("a larger directory can filter packages and search for a connector before entering its sign-in fields", async () => {
  const withFields = {
    ...connector,
    sign_in: "api_key",
    sign_in_fields: [
      {
        key: "address",
        title: "Address",
        help: "Where Harbor runs.",
        secret: false,
      },
      {
        key: "token",
        title: "Token",
        help: "Get this from your Harbor profile.",
        secret: true,
      },
    ],
  };
  const otherConnectors = Array.from({ length: 7 }, (_, index) => ({
    ...connector,
    id: `plugin:fixture-${index}:server`,
    name: `Fixture ${index}`,
    plugin_name: `fixture-${index}`,
    plugin_display_name: `Fixture plugin ${index}`,
  }));
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "list_plugin_connectors":
        return [...otherConnectors, withFields];
      case "list_plugin_folders":
        return [directory];
      case "connect_folder_connector":
        return { ...withFields, status: "connected" };
      case "list_connector_tool_settings":
      case "list_recent_connector_calls":
        return [];
      default:
        throw new Error(command);
    }
  });
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  const search = await screen.findByRole("searchbox", {
    name: "Search connectors and plugins",
  });
  fireEvent.change(search, { target: { value: "No matching service" } });
  expect(screen.getByRole("status").textContent).toContain(
    "No connectors or plugins match",
  );
  fireEvent.change(search, { target: { value: "Harbor" } });
  fireEvent.click(screen.getByRole("radio", { name: "Plugins" }));
  expect(screen.getByRole("button", { name: "Open Harbor" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Add plugin" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Choose folder…" })).toBeNull();
  expect(
    screen.queryByRole("button", { name: "Connect Harbor CRM" }),
  ).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Open Harbor" }));
  expect(screen.getByRole("heading", { name: "Harbor" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Back to Plugins" }));
  expect(
    screen.getByRole<HTMLInputElement>("searchbox", {
      name: "Search connectors and plugins",
    }).value,
  ).toBe("Harbor");
  expect(
    screen.getByRole("radio", { name: "Plugins", checked: true }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("radio", { name: "Connectors" }));
  expect(screen.queryByRole("button", { name: "Open Harbor" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Connect Harbor CRM" }));
  const dialog = within(
    screen.getByRole("dialog", { name: "Connect Harbor CRM" }),
  );
  const address = dialog.getByRole<HTMLInputElement>("textbox", {
    name: "Address",
  });
  const token = dialog.getByLabelText<HTMLInputElement>("Token");
  expect(address.type).toBe("text");
  expect(token.type).toBe("password");
  const connect = dialog.getByRole<HTMLButtonElement>("button", {
    name: "Connect",
  });
  expect(connect.disabled).toBe(true);
  fireEvent.change(address, { target: { value: "https://harbor.test/team" } });
  fireEvent.change(token, { target: { value: "fake-harbor-key" } });
  fireEvent.click(connect);
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("connect_folder_connector", {
      connectorId,
      values: { address: "https://harbor.test/team", token: "fake-harbor-key" },
    }),
  );
});

test("a stopped plugin starts review on Cancel and displays only the changes", async () => {
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  let announce: EventCallback<unknown> | undefined;
  vi.mocked(listen).mockImplementation(async (name, callback) => {
    if (name === "plugin-folder-request") announce = callback;
    return vi.fn<() => void>();
  });
  let requestedFolder: string | null = null;
  let paused = true;
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "list_plugin_connectors":
        return [{ ...connector, plugin_changes_pending: paused }];
      case "list_plugin_folders":
        return [{ ...directory, changes_pending: paused }];
      case "take_plugin_folder_request": {
        const folder = requestedFolder;
        requestedFolder = null;
        return folder;
      }
      case "plugin_folder_prepare":
        return {
          id: "cli-review",
          approval_id: "revision-two@staged-from-command",
          origin,
          folder: directory.folder,
        };
      case "plugin_folder_prepare_update":
        return {
          id: "review-update",
          approval_id: "revision-two@next-generation",
          folder: directory.folder,
          changes: {
            changed_files: 1,
            servers: [
              {
                name: "crm",
                new_tools: ["list_customers"],
                changed_tools: [],
                removed_tools: [],
                added_hosts: ["new.harbor.test"],
                removed_hosts: [],
                command: null,
              },
            ],
          },
        };
      case "plugin_folder_cancel":
        return;
      case "plugin_folder_approve":
        paused = false;
        return directory;
      default:
        throw new Error(command);
    }
  });

  function SettingsAndCliRequests() {
    const [reviewOpen, setReviewOpen] = useState(false);
    return (
      <>
        <PluginsPage
          onOpenSourceControl={vi.fn()}
          onFolderReviewChange={setReviewOpen}
        />
        <PluginFolderRequest paused={reviewOpen} onAdded={vi.fn()} />
      </>
    );
  }
  render(<SettingsAndCliRequests />);
  fireEvent.click(await screen.findByRole("button", { name: "Open Harbor" }));
  const review = screen.getByRole("button", { name: "Review changes…" });
  fireEvent.click(review);
  const dialog = within(await screen.findByRole("dialog"));
  await waitFor(() =>
    expect(document.activeElement).toBe(
      dialog.getByRole("button", { name: "Cancel" }),
    ),
  );
  const added = within(dialog.getByText("List customers").closest("li")!);
  expect(added.getByText("New")).toBeTruthy();
  expect(added.getByText(/Starts blocked\./)).toBeTruthy();
  expect(dialog.getByText("new.harbor.test")).toBeTruthy();
  expect(dialog.getByText("1 file")).toBeTruthy();
  expect(dialog.getByRole("button", { name: "Open folder" })).toBeTruthy();
  expect(dialog.queryByText(/read customer/i)).toBeNull();
  fireEvent.click(dialog.getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(invoke).not.toHaveBeenCalledWith(
    "plugin_folder_approve",
    expect.anything(),
  );
  fireEvent.click(review);
  const approve = await screen.findByRole("button", {
    name: "Approve changes",
  });
  requestedFolder = origin;
  const reads = vi
    .mocked(invoke)
    .mock.calls.filter(
      ([command]) => command === "take_plugin_folder_request",
    ).length;
  announce?.({ event: "plugin-folder-request", id: 1, payload: null });
  await waitFor(() =>
    expect(
      vi
        .mocked(invoke)
        .mock.calls.filter(
          ([command]) => command === "take_plugin_folder_request",
        ).length,
    ).toBeGreaterThan(reads),
  );
  expect(invoke).not.toHaveBeenCalledWith("plugin_folder_prepare", {
    folder: origin,
  });
  fireEvent.click(approve);
  expect(
    await screen.findByRole("dialog", { name: "Add Harbor?" }),
  ).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("plugin_folder_approve", {
    id: "review-update",
  });
});

test("coming back after an edit shows that the plugin stopped, without reading it again on every return", async () => {
  let changed = false;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "list_plugin_connectors")
      return [{ ...connector, plugin_changes_pending: changed }];
    if (command === "list_plugin_folders")
      return [
        changed
          ? {
              ...directory,
              changes_pending: true,
              changed_at: `${new Date().getFullYear()}-06-15T12:00:00Z`,
            }
          : directory,
      ];
    throw new Error(command);
  });
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: "Open Harbor" }));
  expect(screen.getByText("By Harbor Software · Version 1.2.0")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Open folder" })).toBeTruthy();
  const connectorReads = () =>
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "list_plugin_connectors")
      .length;
  const before = connectorReads();
  await act(async () => window.dispatchEvent(new Event("focus")));
  expect(connectorReads()).toBe(before);

  changed = true;
  await act(async () => window.dispatchEvent(new Event("focus")));
  expect(
    await screen.findByText(
      /^Its files changed on .*15.*\. It stays off until you approve the changes\.$/,
    ),
  ).toBeTruthy();
  expect(screen.getByRole("button", { name: "Review changes…" })).toBeTruthy();
});

test("confirmed removal returns to the list before close autofocus", async () => {
  const user = userEvent.setup();
  const preview = {
    name: directory.folder.name,
    approval: "approval-one",
    agents: [{ id: "weekly", name: "Weekly summary" }],
    tickets: 12,
  };
  let installed = true;
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "list_plugin_connectors":
        return [];
      case "list_plugin_folders":
        return installed ? [directory] : [];
      case "plugin_folder_preview_removal":
        return preview;
      case "plugin_folder_remove":
        installed = false;
        return undefined;
      default:
        throw new Error(command);
    }
  });

  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  (await screen.findByRole("button", { name: "Open Harbor" })).focus();
  await user.keyboard("{Enter}");
  const remove = screen.getByRole("button", { name: "Remove plugin…" });
  remove.focus();
  await user.keyboard("{Enter}");
  const dialog = within(
    await screen.findByRole("dialog", { name: "Remove Harbor?" }),
  );
  expect(
    await dialog.findByText("1 Automation agent uses it: Weekly summary"),
  ).toBeTruthy();
  expect(dialog.getByText("12 tickets stay")).toBeTruthy();
  expect(dialog.getByText(/folder stays where it is/)).toBeTruthy();
  await waitFor(() =>
    expect(document.activeElement).toBe(
      dialog.getByRole("button", { name: "Cancel" }),
    ),
  );
  await user.keyboard("{Enter}");
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(invoke).not.toHaveBeenCalledWith(
    "plugin_folder_remove",
    expect.anything(),
  );

  await waitFor(() => expect(document.activeElement).toBe(remove));
  await user.keyboard("{Enter}");
  const reopened = within(
    await screen.findByRole("dialog", { name: "Remove Harbor?" }),
  );
  await waitFor(() =>
    expect(document.activeElement).toBe(
      reopened.getByRole("button", { name: "Cancel" }),
    ),
  );
  await user.tab();
  expect(document.activeElement).toBe(
    reopened.getByRole("button", { name: "Remove plugin" }),
  );
  // Radix delivers close autofocus in a timer after removing the dialog.
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    await act(async () => {
      fireEvent.click(reopened.getByRole("button", { name: "Remove plugin" }));
    });
    expect(invoke).toHaveBeenCalledWith("plugin_folder_remove", {
      confirmation: preview,
    });
    expect(screen.getByRole("button", { name: "Choose bundle…" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Remove plugin…" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Open Harbor" })).toBeNull();
  } finally {
    await act(async () => {
      await vi.runOnlyPendingTimersAsync();
    });
    vi.useRealTimers();
  }
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Choose bundle…" }),
    ),
  );
});

test("a refreshed removal review puts Cancel under the next Enter", async () => {
  const user = userEvent.setup();
  let previewCount = 0;
  let removalCount = 0;
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "list_plugin_connectors":
        return [];
      case "list_plugin_folders":
        return [directory];
      case "plugin_folder_preview_removal":
        return {
          name: directory.folder.name,
          approval: `approval-${++previewCount}`,
          agents: [],
          tickets: previewCount,
        };
      case "plugin_folder_remove":
        removalCount++;
        throw { code: "disk_full", message: "The disk is full." };
      default:
        throw new Error(command);
    }
  });

  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  await user.click(await screen.findByRole("button", { name: "Open Harbor" }));
  await user.click(screen.getByRole("button", { name: "Remove plugin…" }));
  const dialog = within(
    await screen.findByRole("dialog", { name: "Remove Harbor?" }),
  );
  await user.click(dialog.getByRole("button", { name: "Remove plugin" }));
  await dialog.findByRole("button", { name: "Review again" });
  await user.keyboard("{Enter}");
  await dialog.findByText("2 tickets stay");
  expect(document.activeElement).toBe(
    dialog.getByRole("button", { name: "Cancel" }),
  );

  await user.keyboard("{Enter}");
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(removalCount).toBe(1);
});

test("an update that changes only the working folder shows both folders", async () => {
  const before = {
    command: "node",
    args: ["server.mjs"],
    cwd: "./a",
    downloads_code: false,
  };
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "list_plugin_connectors":
        return [];
      case "list_plugin_folders":
        return [{ ...directory, changes_pending: true }];
      case "plugin_folder_prepare_update":
        return {
          id: "working-folder-review",
          approval_id: "revision-two@next-generation",
          folder: directory.folder,
          changes: {
            changed_files: 1,
            servers: [
              {
                name: "crm",
                new_tools: [],
                changed_tools: [],
                removed_tools: [],
                added_hosts: [],
                removed_hosts: [],
                command: { before, after: { ...before, cwd: "./b" } },
              },
            ],
          },
        };
      case "plugin_folder_cancel":
        return null;
      default:
        throw new Error(command);
    }
  });
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: "Open Harbor" }));
  const opener = screen.getByRole("button", { name: "Review changes…" });
  opener.focus();
  const user = userEvent.setup();
  await user.keyboard("{Enter}");
  const dialog = within(await screen.findByRole("dialog"));
  expect(document.activeElement).toBe(
    dialog.getByRole("button", { name: "Cancel" }),
  );
  const folder = within(dialog.getByText("Working folder").closest("li")!);
  expect(folder.getByText("./a")).toBeTruthy();
  expect(folder.getByText("./b")).toBeTruthy();
  expect(dialog.queryByText("Command")).toBeNull();

  await user.keyboard("{Enter}");
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(invoke).toHaveBeenCalledWith("plugin_folder_cancel", {
    id: "working-folder-review",
  });
  expect(invoke).not.toHaveBeenCalledWith(
    "plugin_folder_approve",
    expect.anything(),
  );
});

test.each(["add", "update", "bundle"])(
  "a failed %s approval requires a fresh review",
  async (mode) => {
    const user = userEvent.setup();
    const adding = mode !== "update";
    const fromBundle = mode === "bundle";
    const moved = "/downloads/moved/harbor.zip";
    let reviewCount = 0;
    let available: string | null = null;
    let installed = !adding;
    let changed = !adding;
    const result = {
      ...(fromBundle ? bundle : directory),
      revision: "new-revision",
      approval_id: "initial-revision@previous-generation",
    };
    vi.mocked(open)
      .mockResolvedValueOnce(result.origin)
      .mockResolvedValue(moved);
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      switch (command) {
        case "list_plugin_connectors":
          return [];
        case "list_plugin_folders":
          return installed ? [{ ...result, changes_pending: changed }] : [];
        case "plugin_folder_prepare_update":
        case "plugin_folder_prepare":
          available = `fresh-review-${++reviewCount}`;
          return {
            ...result,
            id: available,
            approval_id: `new-revision@${available}`,
            changes: { changed_files: reviewCount, servers: [] },
          };
        case "plugin_folder_approve": {
          if (!args || !("id" in args) || args.id !== available)
            throw new Error("Review the folder again");
          available = null;
          if (reviewCount === 1)
            throw { code: "disk_full", message: "The disk is full." };
          installed = true;
          changed = false;
          return {
            ...result,
            approval_id: `new-revision@fresh-review-${reviewCount}`,
          };
        }
        case "plugin_folder_cancel":
          return;
        default:
          throw new Error(command);
      }
    });
    render(<PluginsPage onOpenSourceControl={vi.fn()} />);
    if (adding) {
      fireEvent.click(
        await screen.findByRole("button", {
          name: fromBundle ? "Choose bundle…" : "Choose folder…",
        }),
      );
    } else {
      fireEvent.click(
        await screen.findByRole("button", { name: "Open Harbor" }),
      );
      fireEvent.click(screen.getByRole("button", { name: "Review changes…" }));
    }
    const title = adding ? "Add Harbor?" : "Approve the changes to Harbor?";
    const label = adding ? "Add plugin" : "Approve changes";
    const dialog = await screen.findByRole("dialog", { name: title });
    await user.click(within(dialog).getByRole("button", { name: label }));
    await user.click(
      await screen.findByRole("button", { name: "Review again" }),
    );
    const fresh = await screen.findByRole("button", { name: label });
    if (fromBundle)
      expect(invoke).toHaveBeenCalledWith("plugin_folder_prepare", {
        folder: moved,
      });
    if (!adding)
      expect(document.activeElement).toBe(
        within(dialog).getByRole("button", { name: "Cancel" }),
      );
    expect(invoke).not.toHaveBeenCalledWith("plugin_folder_approve", {
      id: "fresh-review-2",
    });
    fireEvent.click(fresh);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(invoke).toHaveBeenCalledWith("plugin_folder_approve", {
      id: "fresh-review-2",
    });
  },
);

test.each([
  { origin: "bundle", state: "previous approval" },
  { origin: "bundle", state: "matching approval" },
  { origin: "bundle", state: "removal pending" },
  { origin: "linked folder", state: "changes pending" },
])(
  "a $origin approval error with $state only recovers an active approval for its staged copy",
  async ({ origin: kind, state }) => {
    const fromBundle = kind === "bundle";
    const previous = fromBundle ? bundle : directory;
    const staged = {
      ...previous,
      approval_id: `${previous.revision}@staged-generation`,
      id: "same-files-review",
    };
    const changes = { changed_files: 0, servers: [] };
    let finished = false;
    vi.mocked(open).mockResolvedValue(previous.origin);
    vi.mocked(invoke).mockImplementation(async (command) => {
      switch (command) {
        case "list_plugin_connectors":
          return [];
        case "list_plugin_folders":
          return [
            finished && state !== "previous approval"
              ? {
                  ...staged,
                  changes_pending: state === "changes pending",
                  removal_pending: state === "removal pending",
                }
              : { ...previous, changes_pending: !fromBundle },
          ];
        case "plugin_folder_prepare":
          expect(fromBundle).toBe(true);
          return { ...staged, update: changes };
        case "plugin_folder_prepare_update":
          expect(fromBundle).toBe(false);
          return { ...staged, changes };
        case "plugin_folder_approve":
          finished = true;
          throw { code: "disk_full", message: "The disk is full." };
        case "plugin_folder_cancel":
          return;
        default:
          throw new Error(command);
      }
    });

    render(<PluginsPage onOpenSourceControl={vi.fn()} />);
    fireEvent.click(await screen.findByRole("button", { name: "Open Harbor" }));
    fireEvent.click(
      screen.getByRole("button", {
        name: fromBundle ? "Choose bundle…" : "Review changes…",
      }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "Approve the changes to Harbor?",
    });
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Approve changes" }),
    );

    if (state === "matching approval" || state === "changes pending") {
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
      expect(invoke).not.toHaveBeenCalledWith("plugin_folder_cancel", {
        id: staged.id,
      });
    } else {
      expect(
        await within(dialog).findByRole("button", { name: "Review again" }),
      ).toBeTruthy();
      expect(within(dialog).getByRole("alert").textContent).toContain(
        "The disk is full, so nothing changed.",
      );
      expect(invoke).toHaveBeenCalledWith("plugin_folder_cancel", {
        id: staged.id,
      });
    }
  },
);

test("an approved plugin update shows restart failure and can retry without approval", async () => {
  const program = {
    command: "node",
    args: ["server.js"],
    cwd: origin,
    downloads_code: false,
  };
  const installed = {
    ...directory,
    folder: {
      ...directory.folder,
      servers: [{ ...directory.folder.servers[0], type: "stdio", program }],
    },
  };
  let phase: "review" | "failed" | "recovered" = "review";
  let canStart = false;
  const startupFailure = {
    code: "program_unavailable",
    message: "The plugin program could not start.",
  };
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "workspace_change_token":
        return phase === "review" ? 1 : phase === "failed" ? 2 : 3;
      case "list_plugin_folders":
        return [
          {
            ...installed,
            revision: phase === "review" ? "revision-one" : "revision-two",
            approval_id:
              phase === "review"
                ? installed.approval_id
                : "revision-two@next-generation",
            changes_pending: phase === "review",
          },
        ];
      case "list_plugin_connectors":
        return [
          {
            ...connector,
            program,
            plugin_changes_pending: phase === "review",
            refresh_pending: phase === "failed",
            refresh_failure: phase === "failed" ? startupFailure : null,
            status: phase === "failed" ? "unavailable" : "connected",
            account:
              phase === "failed"
                ? null
                : { name: "Harbor account", details: null },
          },
        ];
      case "plugin_folder_prepare_update":
        return {
          id: "review-update",
          approval_id: "revision-two@next-generation",
          revision: "revision-two",
          folder: installed.folder,
          changes: { changed_files: 1, servers: [] },
        };
      case "plugin_folder_approve":
        phase = "failed";
        return {
          ...installed,
          revision: "revision-two",
          approval_id: "revision-two@next-generation",
        };
      case "retry_program_connector":
        if (!canStart) throw startupFailure;
        phase = "recovered";
        return;
      case "list_connector_tool_settings":
      case "list_recent_connector_calls":
        return [];
      default:
        throw new Error(command);
    }
  });

  renderScreen(<PluginsPage onOpenSourceControl={vi.fn()} />, {
    wrapper: WorkspaceReads,
  });
  fireEvent.click(await screen.findByRole("button", { name: "Open Harbor" }));
  fireEvent.click(screen.getByRole("button", { name: "Review changes…" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Approve changes" }),
  );

  expect(await screen.findByRole("button", { name: "Try again" })).toBeTruthy();
  expect(
    screen.getByText(
      "Its program couldn’t start. Check its command and working folder, then try again.",
    ),
  ).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.queryByRole("dialog")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Back to Plugins" }));
  fireEvent.click(screen.getByRole("button", { name: "Harbor CRM" }));
  const retry = await screen.findByRole("button", { name: "Try again" });
  fireEvent.click(retry);
  await waitFor(() => expect(retry).not.toHaveProperty("disabled", true));
  expect(screen.getByText(/couldn't start the plugin program/i)).toBeTruthy();
  canStart = true;
  fireEvent.click(retry);
  expect(await screen.findByText("Connected")).toBeTruthy();
  expect(screen.queryByText(/program couldn’t start/i)).toBeNull();
  expect(invoke).toHaveBeenCalledWith("retry_program_connector", {
    connectorId,
  });
  expect(
    vi
      .mocked(invoke)
      .mock.calls.filter(([name]) => name === "plugin_folder_approve"),
  ).toHaveLength(1);
});

test.each(["connected", "failed"] as const)(
  "an open Plugins page updates when a startup connector check finishes (%s)",
  async (finished) => {
    vi.stubGlobal("__TAURI_INTERNALS__", {});
    vi.mocked(listen).mockResolvedValue(() => {});
    let phase: "checking" | typeof finished = "checking";
    vi.mocked(invoke).mockImplementation(async (command) => {
      switch (command) {
        case "list_plugin_folders":
          return [directory];
        case "list_plugin_connectors":
          return [
            {
              ...connector,
              status: phase === "connected" ? "connected" : "unavailable",
              refresh_pending: phase !== "connected",
              refresh_checking: phase === "checking",
              refresh_failure:
                phase === "failed"
                  ? { code: "unavailable", message: "Could not reconnect." }
                  : null,
            },
          ];
        case "list_connector_tool_settings":
        case "list_recent_connector_calls":
          return [];
        default:
          throw new Error(command);
      }
    });
    const unrelatedCall = vi.fn(async () => "ready");
    const unrelatedRead = read({
      key: "startup-check-unrelated",
      call: unrelatedCall,
      failure: "load unrelated data",
    });
    function Unrelated() {
      return <p>{useRead(unrelatedRead, null).value}</p>;
    }
    render(
      <>
        <PluginsPage onOpenSourceControl={vi.fn()} />
        <Unrelated />
      </>,
    );
    // The connector's row and its plugin's row both say so.
    await waitFor(() =>
      expect(screen.getAllByText("Checking…")).toHaveLength(2),
    );
    expect(await screen.findByText("ready")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Open Harbor" }));
    expect(screen.getAllByText("Checking").length).toBeGreaterThan(0);
    expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Back to Plugins" }));
    fireEvent.click(screen.getByRole("button", { name: "Harbor CRM" }));
    expect(screen.getAllByText("Checking").length).toBeGreaterThan(0);
    expect(
      screen.getByText("ticketd is checking the plugin’s tools."),
    ).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();

    const change = vi
      .mocked(listen)
      .mock.calls.find(([event]) => event === "workspace-read-changed")?.[1];
    expect(change).toBeDefined();
    phase = finished;
    act(() => {
      change?.({
        event: "workspace-read-changed",
        id: 1,
        payload: "connector-directory",
      });
    });

    if (finished === "connected") {
      expect(await screen.findAllByText("Connected")).not.toHaveLength(0);
      expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
    } else {
      expect(await screen.findAllByText("Needs a check")).not.toHaveLength(0);
      expect(screen.getByRole("button", { name: "Try again" })).toBeTruthy();
    }
    expect(screen.queryAllByText("Checking")).toHaveLength(0);
    expect(unrelatedCall).toHaveBeenCalledTimes(1);
  },
);

test("a saved hosted connector can retry an incomplete refresh after relaunch", async () => {
  let pending = true;
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "list_plugin_connectors":
        return [
          {
            ...connector,
            refresh_pending: pending,
            status: pending ? "unavailable" : "connected",
            account: pending
              ? null
              : {
                  name: connector.host,
                  details: "https://mcp.harbor.test/team",
                },
          },
        ];
      case "list_plugin_folders":
        return [directory];
      case "retry_program_connector":
        pending = false;
        return;
      case "list_connector_tool_settings":
      case "list_recent_connector_calls":
        return [];
      default:
        throw new Error(command);
    }
  });
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  expect(await screen.findByText("Stopped with Harbor")).toBeTruthy();
  expect(await screen.findByText("Its tools need a check")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Harbor CRM" }));
  expect(screen.getByText(/couldn’t check the plugin’s tools/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Try again" }));
  expect(await screen.findByText("Connected")).toBeTruthy();
  expect(screen.getByText("Connects to")).toBeTruthy();
  expect(screen.getByText(connector.host)).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("retry_program_connector", {
    connectorId,
  });
  expect(screen.queryByRole("dialog")).toBeNull();
});

const packageProgram = {
  command: "node",
  args: ["server.js"],
  cwd: origin,
  downloads_code: false,
};

const pausedConnector = {
  ...connector,
  name: "Paused program",
  program: packageProgram,
  status: "connected",
  program_stopped: true,
};

const healthyConnector = {
  ...pausedConnector,
  id: "plugin:harbor:healthy",
  name: "Healthy program",
  server_name: "healthy",
  program_stopped: false,
};

const programPackage = {
  ...directory,
  folder: {
    ...directory.folder,
    servers: [
      {
        ...directory.folder.servers[0],
        program: packageProgram,
        type: "stdio",
      },
      {
        ...directory.folder.servers[0],
        name: "healthy",
        program: packageProgram,
        type: "stdio",
      },
    ],
  },
};

test("a paused bundle offers a replacement alongside retrying its program", async () => {
  vi.mocked(open).mockResolvedValue(null);
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "list_plugin_connectors") return [pausedConnector];
    if (command === "list_plugin_folders")
      return [{ ...programPackage, bundle: true, origin: bundle.origin }];
    throw new Error(command);
  });
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: "Open Harbor" }));
  expect(await screen.findByRole("button", { name: "Try again" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Choose bundle…" }));
  await waitFor(() =>
    expect(open).toHaveBeenCalledWith(
      expect.objectContaining({ directory: false }),
    ),
  );
  expect(invoke).not.toHaveBeenCalledWith(
    "retry_program_connector",
    expect.anything(),
  );
});

test("a program that kept crashing says so once and shows its last message", async () => {
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "list_plugin_connectors")
      return [
        {
          ...pausedConnector,
          program_last_message: "Error: Cannot find module 'left-pad'",
        },
        healthyConnector,
      ];
    if (command === "list_plugin_folders") return [programPackage];
    throw new Error(command);
  });
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: "Open Harbor" }));
  expect(screen.getByText(/crashed five times in three minutes/)).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getAllByText("Last message")).toHaveLength(1);
  expect(screen.getByText("Error: Cannot find module 'left-pad'")).toBeTruthy();
});

test("a package can retry only its paused program and recovers focus after success", async () => {
  let paused = true;
  let attempts = 0;
  let refuseRetry: (reason: unknown) => void = () => {};
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "list_plugin_connectors":
        return [
          { ...pausedConnector, program_stopped: paused },
          healthyConnector,
        ];
      case "list_plugin_folders":
        return [programPackage];
      case "list_recent_connector_calls":
        return [];
      case "retry_program_connector":
        if (++attempts === 1)
          return new Promise((_, reject) => {
            refuseRetry = reject;
          });
        paused = false;
        return;
      default:
        throw new Error(command);
    }
  });
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);
  expect(await screen.findByText("Stopped with Harbor")).toBeTruthy();
  expect(screen.getByText("Look up customers")).toBeTruthy();
  const packageRow = within(
    await screen.findByRole("list", { name: "Your plugins" }),
  );
  const openPackage = packageRow.getByRole("button", { name: "Open Harbor" });
  expect(within(openPackage).getByText(/program keeps crashing/)).toBeTruthy();
  expect(attempts).toBe(0);

  const openConnector = screen.getByRole("button", { name: "Paused program" });
  fireEvent.click(openConnector);
  expect(screen.getByText(/crashed five times in three minutes/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Back to Plugins" }));
  await waitFor(() => expect(document.activeElement).toBe(openConnector));

  const retry = packageRow.getByRole("button", {
    name: "Try again for Harbor",
  });
  retry.focus();
  fireEvent.click(retry);
  expect(retry.getAttribute("aria-busy")).toBe("true");
  fireEvent.click(retry);
  expect(attempts).toBe(1);
  await act(async () =>
    refuseRetry({
      code: "program_unavailable",
      message: "Synthetic startup failure",
    }),
  );
  expect(await packageRow.findByRole("alert")).toBeTruthy();
  expect(document.activeElement).toBe(retry);
  fireEvent.click(retry);
  await waitFor(() =>
    expect(
      packageRow.queryByRole("button", { name: "Try again for Harbor" }),
    ).toBeNull(),
  );
  expect(screen.queryByText("Stopped with Harbor")).toBeNull();
  expect(packageRow.queryByRole("alert")).toBeNull();
  expect(document.activeElement).toBe(openPackage);
  expect(
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "retry_program_connector"),
  ).toEqual([
    ["retry_program_connector", { connectorId }],
    ["retry_program_connector", { connectorId }],
  ]);
});

test.each([
  [
    "two paused programs",
    [pausedConnector, { ...healthyConnector, program_stopped: true }],
    programPackage,
    "Its programs keep crashing",
    "Try again for Harbor",
  ],
  [
    "a changed package",
    [pausedConnector],
    { ...programPackage, changes_pending: true },
    "Its files changed",
    "Review changes to Harbor",
  ],
  [
    "a pending removal",
    [pausedConnector],
    { ...programPackage, removal_pending: true },
    "Removal pending",
    "More for Harbor",
  ],
  [
    "an initial startup failure",
    [
      {
        ...pausedConnector,
        status: "unavailable",
        program_stopped: false,
        refresh_failure: {
          code: "program_unavailable",
          message: "Synthetic startup failure",
        },
      },
    ],
    programPackage,
    "Its program doesn’t start",
    "Try again for Harbor",
  ],
])(
  "a plugin’s row says why it waits and offers the next step for %s",
  async (_, connectors, plugin, status, action) => {
    vi.mocked(invoke).mockImplementation(async (command) => {
      if (command === "list_plugin_connectors") return connectors;
      if (command === "list_plugin_folders") return [plugin];
      throw new Error(command);
    });
    render(<PluginsPage onOpenSourceControl={vi.fn()} />);
    const packageRow = within(
      await screen.findByRole("list", { name: "Your plugins" }),
    );
    expect(await packageRow.findByText(status)).toBeTruthy();
    expect(
      packageRow
        .getAllByRole("button")
        .map((button) => button.getAttribute("aria-label")),
    ).toEqual(["Open Harbor", action]);
    expect(invoke).not.toHaveBeenCalledWith(
      "retry_program_connector",
      expect.anything(),
    );
  },
);
