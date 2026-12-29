// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { afterEach, expect, test, vi } from "vitest";
import { PluginsPage } from "./PluginsPage";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

test("choosing a folder discloses its publisher, address and tools before approval, then requires explicit Connect", async () => {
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
  };
  const connectorId = "plugin:harbor:crm";
  const connector = {
    id: connectorId,
    name: "Harbor CRM",
    description: "Look up customers",
    sign_in: "none_required",
    sign_in_fields: [],
    status: "disconnected",
    plugin_name: "harbor",
    plugin_display_name: "Harbor",
    host: "mcp.harbor.test",
    opens: "",
    reads: "",
    asks: "",
    uses_browser: false,
    account: null,
  };
  let added = false;
  vi.mocked(open).mockResolvedValue(origin);
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "list_plugin_connectors":
        return added ? [connector] : [];
      case "list_plugin_folders":
        return added ? [directory] : [];
      case "plugin_folder_prepare":
        return { ...directory, id: "preview-one" };
      case "plugin_folder_approve":
        added = true;
        return directory;
      case "connect_folder_connector":
        return { ...connector, status: "connected" };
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
  expect(review.getByText("https://mcp.harbor.test/team")).toBeTruthy();
  expect(review.getByText("read_customer")).toBeTruthy();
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
});
