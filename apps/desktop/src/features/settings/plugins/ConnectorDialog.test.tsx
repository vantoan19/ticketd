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
import type { PluginConnector } from "@/lib/api/plugins";
import { ConnectorDialog } from "./ConnectorDialog";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

test.each([false, true])(
  "a refused folder connection keeps public values (secret field: %s)",
  async (hasSecret) => {
    const connector = {
      id: "plugin:acme:api",
      description: "Search Acme work",
      host: null,
      sign_in: "api_key",
      uses_browser: false,
      account: null,
      name: "Acme",
      plugin_name: "acme",
      opens: "The Acme workspace.",
      reads: "Agents can read issues.",
      asks: "Agents ask before changing issues unless you allow it.",
      status: hasSecret ? "sign_in_again" : "disconnected",
      sign_in_fields: [
        { key: "account", title: "Account", secret: false, help: null },
        ...(hasSecret
          ? [{ key: "key", title: "Key", secret: true, help: null }]
          : []),
      ],
    } satisfies PluginConnector;
    vi.mocked(invoke).mockRejectedValue({
      code: "sign_in_refused",
      message: "Refused",
    });
    const action = hasSecret ? "Sign in again" : "Connect";
    render(
      <ConnectorDialog
        action="connect"
        connector={connector}
        open
        returnFocus={{ current: null }}
        onClose={vi.fn()}
        onExitComplete={vi.fn()}
        onSaved={vi.fn()}
      />,
    );
    const dialog = within(screen.getByRole("dialog"));
    const account = dialog.getByRole<HTMLInputElement>("textbox", {
      name: "Account",
    });
    const key = dialog.queryByLabelText<HTMLInputElement>("Key");
    fireEvent.change(account, { target: { value: "Fixture account" } });
    if (key) fireEvent.change(key, { target: { value: "fake-key" } });
    const submit = dialog.getByRole<HTMLButtonElement>("button", {
      name: action,
    });
    fireEvent.click(submit);
    await dialog.findByRole("alert");
    expect(account.value).toBe("Fixture account");
    expect(submit.disabled).toBe(hasSecret);
    if (key) expect(key.value).toBe("");
    expect(dialog.getByText(connector.opens)).toBeTruthy();
    expect(dialog.getByText(connector.reads)).toBeTruthy();
    expect(dialog.getByText(connector.asks, { exact: false })).toBeTruthy();
    if (hasSecret)
      expect(dialog.getByText(/keeps your tool choices/)).toBeTruthy();
  },
);
