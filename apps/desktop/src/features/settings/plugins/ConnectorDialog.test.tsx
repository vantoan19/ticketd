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
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { ConnectorDetails } from "./ConnectorDetails";
import { ConnectorDialog } from "./ConnectorDialog";
import { ShareLinearSignInDialog } from "./ShareLinearSignInDialog";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

Element.prototype.scrollIntoView ??= () => {};

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

test.each([false, true])(
  "a refused folder connection keeps what was typed (secret field: %s)",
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
        connector={connector}
        open
        returnFocus={{ current: null }}
        onClose={vi.fn()}
        onExitComplete={vi.fn()}
        onSaved={vi.fn()}
      />,
      { wrapper: TestReads },
    );
    const shell = screen.getByRole("dialog");
    const dialog = within(shell);
    expect(shell.dataset.size).toBe("sm");
    expect(dialog.getByTestId("connector-connection-marks")).toBeTruthy();
    const account = dialog.getByRole<HTMLInputElement>("textbox", {
      name: "Account",
    });
    const key = dialog.queryByLabelText<HTMLInputElement>("Key");
    if (hasSecret) expect(key?.type).toBe("password");
    fireEvent.change(account, { target: { value: "Fixture account" } });
    if (key) fireEvent.change(key, { target: { value: "fake-key" } });
    const submit = dialog.getByRole<HTMLButtonElement>("button", {
      name: action,
    });
    fireEvent.click(submit);
    await dialog.findByRole("alert");
    expect(account.value).toBe("Fixture account");
    // Nothing was saved, so the values stay and Connect tries them again.
    expect(submit.disabled).toBe(false);
    if (key) expect(key.value).toBe("fake-key");
    expect(dialog.getByText(connector.opens)).toBeTruthy();
    expect(dialog.getByText(connector.reads)).toBeTruthy();
    expect(dialog.getByText(connector.asks, { exact: false })).toBeTruthy();
    if (hasSecret)
      expect(
        dialog.getByText(
          /If the service asks you to sign in through your browser/,
        ),
      ).toBeTruthy();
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

function renderConnectorDialog(connector: PluginConnector = hostedConnector) {
  const onSaved = vi.fn();
  const onClose = vi.fn();
  const result = render(
    <ConnectorDialog
      connector={connector}
      open
      returnFocus={{ current: null }}
      onClose={onClose}
      onExitComplete={vi.fn()}
      onSaved={onSaved}
    />,
    { wrapper: TestReads },
  );
  return { ...result, onSaved, onClose };
}

test("a new plugin sign-in summarizes access and labels each field before connecting", () => {
  renderConnectorDialog({
    ...hostedConnector,
    sign_in: "api_key",
    sign_in_fields: [
      { key: "server", title: "Team address", secret: false, help: null },
      { key: "token", title: "Access token", secret: true, help: null },
    ],
  });

  const dialog = screen.getByRole("dialog", { name: "Connect Acme" });
  const introduction = document.getElementById(
    dialog.getAttribute("aria-describedby") ?? "",
  )?.textContent;
  expect(introduction).toContain("Agents read whatever the access token opens");
  expect(introduction).toContain("ask before they send or change anything");
  expect(introduction).toContain("keychain");
  expect(
    within(dialog).getByLabelText<HTMLInputElement>("Team address").type,
  ).toBe("text");
  expect(
    within(dialog).getByLabelText<HTMLInputElement>("Access token").type,
  ).toBe("password");
});

test.each(["browser", "browser_or_api_key", "shared Linear sign-in"] as const)(
  "%s reconnect explains that saved tool choices still apply",
  (method) => {
    const connector: PluginConnector = {
      ...hostedConnector,
      id: method === "browser" ? "notion" : "linear",
      name: method === "browser" ? "Notion" : "Linear",
      plugin_name: undefined,
      sign_in:
        method === "shared Linear sign-in" ? "browser_or_api_key" : method,
      status: "sign_in_again",
    };
    if (method === "shared Linear sign-in") {
      render(
        <ShareLinearSignInDialog
          connector={connector}
          sources={[
            {
              id: "linear-source",
              name: "Engineering",
              account: "Synthetic user",
              revision: "first",
            },
          ]}
          open
          returnFocus={{ current: null }}
          onClose={vi.fn()}
          onExitComplete={vi.fn()}
          onSaved={vi.fn()}
        />,
      );
    } else {
      renderConnectorDialog(connector);
    }

    const dialog = within(screen.getByRole("dialog"));
    expect(
      dialog.getByText(
        /Allow, Ask and Block choices still apply to unchanged tools/,
      ),
    ).toBeTruthy();
    expect(dialog.getByText(/New and changed tools stay blocked/)).toBeTruthy();
    expect(
      dialog.queryByText("They ask before they send or change anything"),
    ).toBeNull();
    expect(dialog.queryByText(/Agents read whatever/)).toBeNull();
    expect(dialog.queryByText(/read without asking/)).toBeNull();
  },
);

test("connecting a plugin whose program is missing names what to install", async () => {
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "list_program_source_sign_ins") return [];
    throw { code: "program_not_found", message: "Fixture" };
  });
  renderConnectorDialog({
    ...hostedConnector,
    host: null,
    program: {
      command: "/opt/acme/label-maker",
      args: [],
      cwd: null,
      downloads_code: false,
    },
  });
  const dialog = within(screen.getByRole("dialog"));
  fireEvent.click(dialog.getByRole("button", { name: "Connect" }));

  const alert = await dialog.findByRole("alert");
  expect(alert.textContent).toContain(
    "ticketd can’t find “label-maker”, which its program needs. Install it, then try again.",
  );
});

test("a local program announces a pending connection and can retry after a failure", async () => {
  const connector = {
    ...hostedConnector,
    id: "plugin:acme:local",
    server_name: "local",
    host: null,
    program: {
      command: "node",
      args: ["server.mjs"],
      cwd: null,
      downloads_code: false,
    },
  } satisfies PluginConnector;
  const connected = {
    ...connector,
    status: "connected",
  } satisfies PluginConnector;
  const startup = deferred<void>();
  const connect = vi
    .fn<() => Promise<PluginConnector>>()
    .mockImplementationOnce(async () => {
      await startup.promise;
      throw { code: "program_unavailable", message: "Could not start" };
    })
    .mockResolvedValueOnce(connected);
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "list_program_source_sign_ins":
        return [];
      case "connect_folder_connector":
        return connect();
      default:
        throw new Error(`Unexpected command: ${command}`);
    }
  });

  const { onClose, onSaved } = renderConnectorDialog(connector);
  const dialog = within(screen.getByRole("dialog"));
  const submit = dialog.getByRole<HTMLButtonElement>("button", {
    name: "Connect",
  });
  const cancel = dialog.getByRole<HTMLButtonElement>("button", {
    name: "Cancel",
  });
  const close = dialog.getByRole<HTMLButtonElement>("button", {
    name: "Close",
  });
  submit.focus();
  fireEvent.click(submit);

  expect(dialog.getByRole("status").textContent).toBe(
    "Waiting for the local program to respond.",
  );
  expect(dialog.getByRole("button", { name: "Connecting…" })).toBe(submit);
  expect(document.activeElement).toBe(submit);
  expect(submit.getAttribute("aria-disabled")).toBe("true");
  expect(cancel.disabled).toBe(true);
  expect(close.disabled).toBe(true);
  fireEvent.click(submit);
  fireEvent.keyDown(submit, { key: "Escape" });
  expect(connect).toHaveBeenCalledTimes(1);
  expect(onClose).not.toHaveBeenCalled();

  await act(async () => startup.resolve());
  expect(dialog.getByRole("alert").textContent).toContain(
    "Check the program’s command and working folder, then try again.",
  );
  expect(dialog.getByRole("status").textContent).toBe("");
  expect(dialog.getByRole("button", { name: "Connect" })).toBe(submit);
  expect(submit.getAttribute("aria-disabled")).toBeNull();
  expect(cancel.disabled).toBe(false);
  expect(close.disabled).toBe(false);
  expect(onSaved).not.toHaveBeenCalled();

  fireEvent.click(submit);
  await waitFor(() => expect(onSaved).toHaveBeenCalledWith(connected));
  expect(connect).toHaveBeenCalledTimes(2);
});

test.each(["MacIntel", "Win32", "Linux x86_64"])(
  "the connection explains the keychain fallback only where it applies on %s",
  (platform) => {
    const getPlatform = vi
      .spyOn(window.navigator, "platform", "get")
      .mockReturnValue(platform);
    try {
      renderConnectorDialog({
        ...hostedConnector,
        id: "notion",
        name: "Notion",
        plugin_name: undefined,
        sign_in: "browser",
        status: "disconnected",
      });
      const dialog = within(screen.getByRole("dialog"));
      expect(
        dialog.getByText(/It never syncs, and agents never see it/),
      ).toBeTruthy();
      expect(Boolean(dialog.queryByText(/until ticketd closes/))).toBe(
        platform.startsWith("Linux"),
      );
    } finally {
      getPlatform.mockRestore();
    }
  },
);

test("keyboard focus follows browser sign-in from preparation to consent", async () => {
  const prompt = deferred<typeof hostedPrompt>();
  vi.mocked(invoke).mockReturnValueOnce(prompt.promise);
  renderConnectorDialog({
    ...hostedConnector,
    id: "notion",
    name: "Notion",
    plugin_name: undefined,
    sign_in: "browser",
  });
  const useBrowser = screen.getByRole("button", {
    name: "Continue in browser",
  });
  useBrowser.focus();
  fireEvent.click(useBrowser);
  await act(() => prompt.resolve(hostedPrompt));
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Open browser" }),
  );
});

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
  const calls = (operation: string) =>
    vi.mocked(invoke).mock.calls.filter(([command]) => command === operation);
  const { onSaved } = renderConnectorDialog();
  expect(screen.getByText("Comes with Acme Tools")).toBeTruthy();
  expect(screen.queryByText("No sign-in is required.")).toBeNull();
  expect(calls("connect_folder_connector")).toHaveLength(0);
  expect(calls("open_plugin_connector_browser")).toHaveLength(0);

  fireEvent.click(screen.getByRole("button", { name: "Connect" }));
  const continueButton = await screen.findByRole("button", {
    name: "Continue in browser",
  });
  expect(document.activeElement).toBe(continueButton);
  expect(screen.getByText(hostedPrompt.host)).toBeTruthy();
  expect(screen.getByText("Where the sign-in stays")).toBeTruthy();
  expect(calls("connect_folder_connector")).toEqual([
    [
      "connect_folder_connector",
      { connectorId: hostedConnector.id, values: {} },
    ],
  ]);
  expect(calls("open_plugin_connector_browser")).toHaveLength(0);

  fireEvent.click(continueButton);
  const reopen = await screen.findByRole("button", { name: "Open again" });
  fireEvent.click(reopen);
  const callsForAttempt = (operation: string) =>
    calls(operation).filter(
      ([, args]) =>
        args &&
        "attemptId" in args &&
        args.attemptId === hostedPrompt.attempt_id,
    );
  await waitFor(() =>
    expect(callsForAttempt("open_plugin_connector_browser")).toHaveLength(2),
  );
  expect(callsForAttempt("finish_plugin_connector_browser")).toHaveLength(1);
  expect(onSaved).not.toHaveBeenCalled();

  await act(() => exchange.resolve(hostedConnected));
  await screen.findByRole("heading", { name: "Connected to Acme" });
  fireEvent.click(screen.getByText("Close"));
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
  const { onClose, onSaved } = renderConnectorDialog({
    ...hostedConnected,
    sign_in: "browser",
    status: "sign_in_again",
  });
  expect(screen.getByText(/clears tool approvals/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Sign in again" }));
  const continueInBrowser = await screen.findByRole("button", {
    name: "Continue in browser",
  });
  expect(screen.getByText(/clears tool approvals/)).toBeTruthy();
  fireEvent.click(continueInBrowser);
  const alert = await screen.findByRole("alert");
  expect(document.activeElement).toBe(alert.parentElement);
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
  const { onSaved, unmount } = renderConnectorDialog();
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
  const { onSaved } = renderConnectorDialog();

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
      onDisconnected={vi.fn()}
    />,
    { wrapper: TestReads },
  );

  const signedIn = screen.getByText("Signed in").parentElement;
  expect(signedIn?.textContent).toBe("Signed inIn your browser");
  expect(screen.getByText(hostedConnected.description)).toBeTruthy();
  expect(screen.queryByText("No sign-in needed")).toBeNull();
  await act(async () => {});
});

test("a disconnected folder connector offers fresh Connect despite an old refresh error", async () => {
  const onReconnect = vi.fn();
  vi.mocked(invoke).mockResolvedValue([]);
  const props = {
    directoryFailure: null,
    onBack: vi.fn(),
    onRefresh: vi.fn().mockResolvedValue(undefined),
    onReconnect,
    onDisconnected: vi.fn(),
  };
  const failed = {
    ...hostedConnected,
    refresh_failure: { code: "unavailable", message: "Could not reconnect" },
  };
  const { rerender } = render(
    <ConnectorDetails {...props} connector={failed} />,
    { wrapper: TestReads },
  );
  expect(screen.getByRole("button", { name: "Try again" })).toBeTruthy();

  rerender(
    <ConnectorDetails
      {...props}
      connector={{ ...failed, status: "disconnected", uses_browser: false }}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Connect" }));
  expect(onReconnect).toHaveBeenCalledOnce();
  expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
});

test("an open program dialog refreshes saved source sign-ins and asks again if the selected account changes", async () => {
  const signal = fakeChangeSignal();
  const source = {
    id: "acme-source",
    name: "Acme tickets",
    account: "Old account",
    revision: "18fe9199-5b23-4af1-bcff-b5e13d8db290",
    approval: "approved-source",
    settings: {},
    secret_fields: ["key"],
  };
  const replacement = {
    ...source,
    account: "New account",
    revision: "9f8ebdee-6455-443e-ab16-63478c02edd8",
  };
  let saved = source;
  const programConnector = {
    ...hostedConnector,
    sign_in: "api_key",
    sign_in_fields: [
      { key: "key", title: "Acme key", secret: true, help: null },
    ],
    program: {
      command: "./acme-mcp",
      args: [],
      cwd: null,
      downloads_code: false,
    },
  } satisfies PluginConnector;
  const onSaved = vi.fn();
  vi.mocked(invoke).mockImplementation((command) => {
    if (command === "list_program_source_sign_ins")
      return Promise.resolve([saved]);
    if (command === "share_program_source_sign_in")
      return Promise.resolve({ ...programConnector, status: "connected" });
    throw new Error(`Unexpected command: ${command}`);
  });
  render(
    <TestReads signal={signal}>
      <ConnectorDialog
        connector={programConnector}
        open
        returnFocus={{ current: null }}
        onClose={vi.fn()}
        onExitComplete={vi.fn()}
        onSaved={onSaved}
      />
    </TestReads>,
  );

  const select = await screen.findByRole("combobox", { name: "Sign-in" });
  fireEvent.keyDown(select, { key: "Enter" });
  fireEvent.click(await screen.findByRole("option", { name: /Old account/ }));
  expect(screen.getByText(/will use.*Old account/)).toBeTruthy();

  saved = replacement;
  await act(async () => signal.change());
  await waitFor(() =>
    expect(screen.queryByText(/will use.*Old account/)).toBeNull(),
  );
  const connect = screen.getByRole<HTMLButtonElement>("button", {
    name: "Connect",
  });
  expect(connect.disabled).toBe(true);

  fireEvent.keyDown(select, { key: "Enter" });
  fireEvent.click(await screen.findByRole("option", { name: /New account/ }));
  fireEvent.click(connect);
  await waitFor(() => expect(onSaved).toHaveBeenCalledOnce());
  expect(invoke).toHaveBeenCalledWith("share_program_source_sign_in", {
    connectorId: programConnector.id,
    sourceId: replacement.id,
    revision: replacement.revision,
    approval: replacement.approval,
  });
});
