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
import { afterEach, expect, test, vi } from "vitest";
import { PluginsPage } from "./PluginsPage";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

const github = {
  id: "github",
  name: "GitHub",
  description: "GitHub access through the GitHub CLI",
  host: "github.com",
  opens: "Repositories your GitHub CLI login can access.",
  reads: "",
  asks: "",
  sign_in: "github_cli",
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
  sign_in: "api_key",
  status: "disconnected",
  account: null,
};

test("a first visit shows how connectors work and uses the existing GitHub CLI login", async () => {
  vi.mocked(invoke).mockResolvedValue([github, linear]);
  const openSourceControl = vi.fn();
  render(<PluginsPage onOpenSourceControl={openSourceControl} />);

  expect(await screen.findByText("sample-user · Your gh login")).toBeTruthy();
  expect(screen.getByTestId("plugins-picture")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Connect GitHub" })).toBeNull();
  fireEvent.click(
    screen.getByRole("button", { name: "Open GitHub in Source Control" }),
  );
  expect(openSourceControl).toHaveBeenCalledOnce();
});

test("a refused key leaves Linear disconnected without exposing the key, and a valid key can be disconnected", async () => {
  const syntheticKey = "fake-linear-key";
  const connected = {
    ...linear,
    status: "session_only",
    account: { name: "Sample Viewer", details: "Sample Studio" },
  };
  vi.mocked(invoke)
    .mockResolvedValueOnce([github, linear])
    .mockRejectedValueOnce({
      code: "sign_in_refused",
      message: `The service echoed ${syntheticKey}`,
    })
    .mockResolvedValueOnce(connected)
    .mockResolvedValueOnce(linear);
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  fireEvent.click(
    await screen.findByRole("button", { name: "Connect Linear" }),
  );
  const dialog = within(screen.getByRole("dialog", { name: "Connect Linear" }));
  const disclosures = dialog.getAllByRole("listitem").slice(0, 4);
  expect(
    disclosures.map((item) => item.querySelector("strong")?.textContent),
  ).toEqual([
    "What your key opens",
    "Agents can read",
    "Agents ask first",
    "Where the key stays",
  ]);

  const keyField = dialog.getByLabelText(
    "Paste the key here",
  ) as HTMLInputElement;
  expect(keyField.type).toBe("password");
  fireEvent.change(keyField, { target: { value: syntheticKey } });
  fireEvent.click(dialog.getByRole("button", { name: "Connect" }));

  expect(await dialog.findByText("Linear refused this key.")).toBeTruthy();
  expect(keyField.value).toBe("");
  fireEvent.click(dialog.getByRole("button", { name: "Details" }));
  expect(dialog.queryByText(syntheticKey, { exact: false })).toBeNull();
  expect(vi.mocked(invoke)).toHaveBeenLastCalledWith(
    "connect_plugin_connector",
    {
      connectorId: "linear",
      key: syntheticKey,
    },
  );

  fireEvent.change(keyField, { target: { value: "second-fake-key" } });
  fireEvent.click(dialog.getByRole("button", { name: "Connect" }));
  await waitFor(() =>
    expect(document.body.style.pointerEvents).not.toBe("none"),
  );
  fireEvent.click(await screen.findByRole("button", { name: "Open Linear" }));
  expect(screen.getByText("Sample Viewer")).toBeTruthy();
  expect(screen.getByText("Sample Studio")).toBeTruthy();
  expect(screen.getByText("mcp.example.test")).toBeTruthy();
  expect(screen.getByText(/until ticketd closes/)).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Disconnect…" }));
  const confirm = within(
    screen.getByRole("dialog", { name: "Disconnect Linear?" }),
  );
  fireEvent.click(confirm.getByRole("button", { name: "Disconnect" }));
  expect(
    await screen.findByRole("button", { name: "Connect Linear" }),
  ).toBeTruthy();
  expect(screen.queryByText("Sample Studio")).toBeNull();
  expect(vi.mocked(invoke)).toHaveBeenLastCalledWith(
    "disconnect_plugin_connector",
    {
      connectorId: "linear",
    },
  );
});

test.each([
  ["sign_in_again", "Sign-in ended"],
  ["unavailable", "Keychain unavailable"],
])("a saved %s sign-in can still be disconnected", async (status, label) => {
  vi.mocked(invoke)
    .mockResolvedValueOnce([
      {
        ...linear,
        status,
        account: { name: "Sample Studio", details: null },
      },
    ])
    .mockResolvedValueOnce(linear);
  render(<PluginsPage onOpenSourceControl={vi.fn()} />);

  fireEvent.click(await screen.findByRole("button", { name: "Open Linear" }));
  expect(
    screen.getByText(label, { selector: '[data-slot="status-label"]' }),
  ).toBeTruthy();
  if (status === "sign_in_again") {
    expect(screen.getByRole("button", { name: "Sign in again" })).toBeTruthy();
  }

  fireEvent.click(screen.getByRole("button", { name: "Disconnect…" }));
  const confirm = within(
    screen.getByRole("dialog", { name: "Disconnect Linear?" }),
  );
  fireEvent.click(confirm.getByRole("button", { name: "Disconnect" }));
  expect(
    await screen.findByRole("button", { name: "Connect Linear" }),
  ).toBeTruthy();
});
