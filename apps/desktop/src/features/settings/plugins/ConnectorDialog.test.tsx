// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, expect, test, vi } from "vitest";
import type { PluginConnector } from "@/lib/api/plugins";
import { TestReads } from "@/lib/workspace-reads/testing";
import { ConnectorDetails } from "./ConnectorDetails";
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

const hostedConnector = {
  id: "plugin:acme:hosted",
  name: "Acme",
  plugin_name: "acme",
  plugin_display_name: "Acme Tools",
  server_name: "hosted",
  description: "Look up Acme issues",
  host: "mcp.acme.test",
  opens: "The tools this service makes available.",
  reads: "Agents can read issues.",
  asks: "Agents ask before changing issues.",
  sign_in: "none_required",
  sign_in_fields: [],
  uses_browser: false,
  status: "disconnected",
  account: null,
} satisfies PluginConnector;
const hostedPrompt = {
  attempt_id: "18fe9199-5b23-4af1-bcff-b5e13d8db290",
  host: "accounts.acme.test",
};
const hostedConnected = {
  ...hostedConnector,
  status: "connected",
  uses_browser: true,
} satisfies PluginConnector;

function deferred<T>() {
  let resolve: (value: T) => void = () => {};
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { resolve, promise };
}

function renderHosted(connector: PluginConnector = hostedConnector) {
  const onSaved = vi.fn();
  const onClose = vi.fn();
  const result = render(
    <ConnectorDialog
      action="connect"
      connector={connector}
      open
      returnFocus={{ current: null }}
      onClose={onClose}
      onExitComplete={vi.fn()}
      onSaved={onSaved}
    />,
  );
  return { ...result, onSaved, onClose };
}

test("hosted sign-in opens and reopens the same attempt only after consent", async () => {
  const exchange = deferred<PluginConnector>();
  vi.mocked(invoke).mockImplementation((command) => {
    switch (command) {
      case "connect_folder_connector":
        return Promise.resolve(hostedPrompt);
      case "open_plugin_connector_browser":
        return Promise.resolve();
      case "finish_plugin_connector_browser":
        return exchange.promise;
      default:
        throw new Error(`Unexpected command: ${command}`);
    }
  });
  const { onSaved } = renderHosted();
  expect(screen.getByText("Comes with Acme Tools")).toBeTruthy();
  expect(screen.queryByText("No sign-in is required.")).toBeNull();
  expect(invoke).not.toHaveBeenCalled();

  fireEvent.click(screen.getByRole("button", { name: "Connect" }));
  const continueButton = await screen.findByRole("button", {
    name: "Continue in browser",
  });
  expect(screen.getByText(hostedPrompt.host)).toBeTruthy();
  expect(screen.getByText("Where the sign-in stays")).toBeTruthy();
  expect(invoke).toHaveBeenCalledExactlyOnceWith("connect_folder_connector", {
    connectorId: hostedConnector.id,
    values: {},
  });

  fireEvent.click(continueButton);
  const reopen = await screen.findByRole("button", { name: "Open again" });
  fireEvent.click(reopen);
  await waitFor(() => expect(invoke).toHaveBeenCalledTimes(4));
  expect(vi.mocked(invoke).mock.calls.slice(1)).toEqual([
    ["open_plugin_connector_browser", { attemptId: hostedPrompt.attempt_id }],
    ["finish_plugin_connector_browser", { attemptId: hostedPrompt.attempt_id }],
    ["open_plugin_connector_browser", { attemptId: hostedPrompt.attempt_id }],
  ]);
  expect(onSaved).not.toHaveBeenCalled();

  await act(() => exchange.resolve(hostedConnected));
  await screen.findByRole("heading", { name: "Connected to Acme" });
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  expect(onSaved).toHaveBeenCalledExactlyOnceWith(hostedConnected);
});

test("a denied hosted reconnect retries through the folder and can be cancelled", async () => {
  const renewedPrompt = {
    ...hostedPrompt,
    attempt_id: "9f8ebdee-6455-443e-ab16-63478c02edd8",
  };
  vi.mocked(invoke)
    .mockResolvedValueOnce(hostedPrompt)
    .mockResolvedValueOnce(undefined)
    .mockRejectedValueOnce({
      code: "browser_sign_in_denied",
      message: "Sign-in was declined",
    })
    .mockResolvedValueOnce(renewedPrompt)
    .mockResolvedValueOnce(true);
  const { onClose, onSaved } = renderHosted({
    ...hostedConnected,
    sign_in: "browser",
    status: "sign_in_again",
  });
  fireEvent.click(screen.getByRole("button", { name: "Sign in again" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Continue in browser" }),
  );
  await screen.findByRole("alert");
  expect(screen.queryByRole("button", { name: "Use an API key" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Try again" }));
  await screen.findByRole("button", { name: "Continue in browser" });
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(onClose).toHaveBeenCalledOnce());

  expect(invoke).toHaveBeenNthCalledWith(4, "connect_folder_connector", {
    connectorId: hostedConnector.id,
    values: {},
  });
  expect(invoke).toHaveBeenLastCalledWith("cancel_plugin_connector_browser", {
    attemptId: renewedPrompt.attempt_id,
  });
  expect(onSaved).not.toHaveBeenCalled();
});

test("unmounting during hosted Connect cancels a prompt that arrives later", async () => {
  const probe = deferred<typeof hostedPrompt>();
  vi.mocked(invoke)
    .mockReturnValueOnce(probe.promise)
    .mockResolvedValueOnce(true);
  const { onSaved, unmount } = renderHosted();
  fireEvent.click(screen.getByRole("button", { name: "Connect" }));
  unmount();

  await act(() => probe.resolve(hostedPrompt));
  expect(invoke).toHaveBeenCalledTimes(2);
  expect(invoke).toHaveBeenLastCalledWith("cancel_plugin_connector_browser", {
    attemptId: hostedPrompt.attempt_id,
  });
  expect(onSaved).not.toHaveBeenCalled();
});

test("a hosted server that connects anonymously saves immediately", async () => {
  const anonymous = { ...hostedConnected, uses_browser: false };
  vi.mocked(invoke).mockResolvedValueOnce(anonymous);
  const { onSaved } = renderHosted();

  fireEvent.click(screen.getByRole("button", { name: "Connect" }));

  await waitFor(() =>
    expect(onSaved).toHaveBeenCalledExactlyOnceWith(anonymous),
  );
  expect(invoke).toHaveBeenCalledExactlyOnceWith("connect_folder_connector", {
    connectorId: hostedConnector.id,
    values: {},
  });
});

test("hosted browser details show the saved sign-in without a fabricated account", async () => {
  vi.mocked(invoke).mockResolvedValue([]);
  render(
    <ConnectorDetails
      connector={hostedConnected}
      directoryFailure={null}
      onBack={vi.fn()}
      onRefresh={vi.fn().mockResolvedValue(undefined)}
      onReconnect={vi.fn()}
      onDisconnect={vi.fn()}
    />,
    { wrapper: TestReads },
  );

  expect(screen.getByText("Sign-in method")).toBeTruthy();
  expect(screen.getByText("Browser", { exact: true })).toBeTruthy();
  expect(screen.queryByText("Account", { exact: true })).toBeNull();
  expect(screen.queryByText("No sign-in required")).toBeNull();
  await act(async () => {});
});
