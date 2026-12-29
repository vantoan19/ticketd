// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, expect, test, vi } from "vitest";
import { ChatConnectorRecovery } from "./ChatConnectorRecovery";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

test.each([
  ["connect", "disconnected", "Connect", "Connect Linear"],
  [
    "sign_in_again",
    "sign_in_again",
    "Sign in again",
    "Sign in again to Linear",
  ],
] as const)(
  "the Chat's %s card opens Linear sign-in in place",
  async (recovery, status, action, title) => {
    const connector = {
      id: "linear",
      name: "Linear",
      description: "Linear issues",
      host: "mcp.example.test",
      opens: "Teams the account can open.",
      reads: "Issues and comments.",
      asks: "Changes.",
      sign_in: "browser_or_api_key",
      uses_browser: false,
      status,
      account: null,
    };
    vi.mocked(invoke)
      .mockResolvedValueOnce([connector])
      .mockResolvedValueOnce({ ...connector, status: "connected" });
    render(<ChatConnectorRecovery recovery={recovery} />);
    fireEvent.click(screen.getByRole("button", { name: action, exact: true }));
    const dialog = within(await screen.findByRole("dialog", { name: title }));
    fireEvent.change(dialog.getByLabelText("Paste the key here"), {
      target: { value: "test-key" },
    });
    fireEvent.click(dialog.getByRole("button", { name: action, exact: true }));
    expect(
      await screen.findByText(/Connected to Linear. Ask your agent/),
    ).toBeTruthy();
    expect(invoke).toHaveBeenLastCalledWith("connect_plugin_connector", {
      connectorId: "linear",
      key: "test-key",
    });
  },
);
