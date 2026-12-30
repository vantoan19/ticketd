// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render as renderChat,
  screen,
  within,
} from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, expect, test, vi } from "vitest";
import { type ReactElement, useCallback, useState } from "react";
import { PluginFolderRequest } from "@/features/settings/plugins/PluginFolderRequest";
import { PausePluginFolderRequests } from "@/features/settings/plugins/plugin-folder-request-pause";
import { pluginFoldersClient } from "@/lib/api/plugin-folders";
import { TestReads } from "@/lib/workspace-reads/testing";
import { deferred } from "@/lib/workspace-reads/test-support";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { ChatConnectorRecovery } from "./ChatConnectorRecovery";
import { ChatClientContext, type TranscriptItem } from "./client";
import { chatState, createMockChatClient } from "./mock-client";
import { turns } from "./model";
import { Transcript } from "./Transcript";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
Element.prototype.scrollIntoView ??= () => {};

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
  vi.restoreAllMocks();
});

function render(chat: ReactElement) {
  return renderChat(chat, { wrapper: TestReads });
}

const linear = {
  id: "linear",
  name: "Linear",
  description: "Linear issues",
  host: "mcp.example.test",
  opens: "Teams the account can open.",
  reads: "Issues and comments.",
  asks: "Changes.",
  sign_in: "browser_or_api_key",
  uses_browser: false,
  status: "disconnected",
  account: null,
};

const engineering = {
  id: "linear-1",
  name: "Engineering",
  account: "Riley",
  revision: "first",
};
const design = {
  id: "linear-2",
  name: "Design",
  account: "Sam",
  revision: "second",
};

test.each(
  [[engineering], [engineering, design]].map((sources) => ({ sources })),
)(
  "Chat offers an explicit saved Linear sign-in with $sources",
  async ({ sources }) => {
    const selected = sources.at(-1)!;
    vi.mocked(invoke)
      .mockResolvedValueOnce([{ ...linear, linear_sources: sources }])
      .mockResolvedValueOnce({ ...linear, status: "connected" });
    render(<ChatConnectorRecovery connectorId="linear" recovery="connect" />);
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));
    const dialog = within(
      await screen.findByRole("dialog", { name: "Let agents use Linear" }),
    );
    const share = dialog.getByRole<HTMLButtonElement>("button", {
      name: "Let agents use it",
    });
    if (sources.length > 1) {
      expect(share.disabled).toBe(true);
      fireEvent.keyDown(
        dialog.getByRole("combobox", { name: "Ticket source" }),
        { key: "Enter" },
      );
      fireEvent.click(
        await screen.findByRole("option", { name: "Design · Sam" }),
      );
    }
    expect(
      dialog.getByText(
        `Agents will use your sign-in for tickets, ${selected.account}.`,
      ),
    ).toBeTruthy();
    expect(invoke).not.toHaveBeenCalledWith(
      "share_linear_source_sign_in",
      expect.anything(),
    );
    fireEvent.click(share);
    expect(
      await screen.findByText(/Connected to Linear. Ask your agent/),
    ).toBeTruthy();
    expect(invoke).toHaveBeenCalledWith("share_linear_source_sign_in", {
      sourceId: selected.id,
      revision: selected.revision,
    });
  },
);

test("Chat can use a new Linear sign-in without sharing a saved one", async () => {
  vi.mocked(invoke).mockResolvedValueOnce([
    { ...linear, linear_sources: [engineering] },
  ]);
  render(<ChatConnectorRecovery connectorId="linear" recovery="connect" />);
  fireEvent.click(screen.getByRole("button", { name: "Connect" }));
  const dialog = within(
    await screen.findByRole("dialog", { name: "Let agents use Linear" }),
  );
  fireEvent.click(dialog.getByRole("button", { name: "Use a new sign-in" }));
  expect(
    await screen.findByRole("dialog", { name: "Connect Linear" }),
  ).toBeTruthy();
  expect(invoke).not.toHaveBeenCalledWith(
    "share_linear_source_sign_in",
    expect.anything(),
  );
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
    const connector = { ...linear, status };
    vi.mocked(invoke)
      .mockResolvedValueOnce([connector])
      .mockResolvedValueOnce({ ...connector, status: "connected" });
    render(<ChatConnectorRecovery connectorId="linear" recovery={recovery} />);
    fireEvent.click(screen.getByRole("button", { name: action }));
    const dialog = within(await screen.findByRole("dialog", { name: title }));
    fireEvent.change(dialog.getByLabelText("Paste the key here"), {
      target: { value: "test-key" },
    });
    fireEvent.click(dialog.getByRole("button", { name: action }));
    expect(
      await screen.findByText(/Connected to Linear. Ask your agent/),
    ).toBeTruthy();
    expect(invoke).toHaveBeenLastCalledWith("connect_plugin_connector", {
      connectorId: "linear",
      key: "test-key",
    });
  },
);

test("a removed connector never opens recovery for another connector with the same name", async () => {
  vi.mocked(invoke).mockResolvedValueOnce([
    { ...linear, id: "plugin:another:linear", status: "sign_in_again" },
  ]);
  render(
    <ChatConnectorRecovery connectorId="linear" recovery="sign_in_again" />,
  );

  fireEvent.click(screen.getByRole("button", { name: "Sign in again" }));

  expect(await screen.findByText(/This connector is unavailable/)).toBeTruthy();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(invoke).toHaveBeenCalledExactlyOnceWith("list_plugin_connectors");
});

test.each(["sign_in_again", "connected"])(
  "a stopped plugin with status %s points to file review instead of sign-in",
  async (status) => {
    const connector = {
      ...linear,
      id: "plugin:harbor:harbor-crm",
      name: "Harbor CRM",
      status,
      plugin_changes_pending: true,
    };
    const lookup = deferred<(typeof connector)[]>();
    vi.mocked(invoke).mockReturnValueOnce(lookup.promise);
    const navigate = vi.fn();
    render(
      <SettingsNavigation value={navigate}>
        <ChatConnectorRecovery
          connectorId={connector.id}
          recovery="sign_in_again"
        />
      </SettingsNavigation>,
    );

    const opener = screen.getByRole("button", { name: "Sign in again" });
    opener.focus();
    fireEvent.click(opener);
    await act(async () => {
      lookup.resolve([connector]);
      // Let an animation frame run while React still holds the commit.
      await new Promise<void>((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
      );
    });

    const notice = screen.getByText(/Review the plugin’s changed files/);
    expect(notice.getAttribute("role")).toBe("status");
    expect(document.activeElement).toBe(notice);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.queryByRole("button", { name: "Sign in again" })).toBeNull();
    expect(invoke).toHaveBeenCalledExactlyOnceWith("list_plugin_connectors");
    fireEvent.click(
      screen.getByRole("button", { name: "Open Plugins in Settings" }),
    );
    expect(navigate).toHaveBeenCalledExactlyOnceWith("plugins");
  },
);

test("stopped plugin recovery respects focus moved to the composer during lookup", async () => {
  const connector = {
    ...linear,
    id: "plugin:harbor:crm",
    plugin_changes_pending: true,
  };
  const lookup = deferred<(typeof connector)[]>();
  vi.mocked(invoke).mockReturnValueOnce(lookup.promise);
  render(
    <>
      <ChatConnectorRecovery
        connectorId={connector.id}
        recovery="sign_in_again"
      />
      <textarea aria-label="Message" />
    </>,
  );
  const opener = screen.getByRole("button", { name: "Sign in again" });
  opener.focus();
  fireEvent.click(opener);
  const composer = screen.getByRole("textbox", { name: "Message" });
  composer.focus();
  await act(async () => lookup.resolve([connector]));
  expect(screen.getByText(/Review the plugin’s changed files/)).toBeTruthy();
  await act(
    async () =>
      new Promise<void>((resolve) => requestAnimationFrame(() => resolve())),
  );
  expect(document.activeElement).toBe(composer);
});

test("a queued plugin folder request waits for the Chat sign-in dialog to exit", async () => {
  const origin = "/fixtures/harbor";
  let sendFolder: ((folder: string) => void) | undefined;
  vi.spyOn(pluginFoldersClient, "listen").mockImplementation(
    async (onRequest) => {
      sendFolder = onRequest;
      return () => {};
    },
  );
  const prepare = vi.spyOn(pluginFoldersClient, "prepare").mockResolvedValue({
    id: "harbor-preview",
    approval_id: "harbor@staged-generation",
    origin,
    folder: {
      name: "harbor",
      display_name: "Harbor",
      version: null,
      publisher: null,
      warnings: [],
      servers: [],
    },
  });
  vi.spyOn(pluginFoldersClient, "cancel").mockResolvedValue(undefined);
  vi.mocked(invoke).mockResolvedValueOnce([linear]);
  function ChatWithFolderRequests() {
    const [paused, setPaused] = useState(false);
    const pause = useCallback(() => {
      setPaused(true);
      return () => setPaused(false);
    }, []);
    return (
      <PausePluginFolderRequests value={pause}>
        <ChatConnectorRecovery connectorId="linear" recovery="connect" />
        <PluginFolderRequest paused={paused} onAdded={vi.fn()} />
      </PausePluginFolderRequests>
    );
  }
  render(<ChatWithFolderRequests />);
  fireEvent.click(screen.getByRole("button", { name: "Connect" }));
  const signIn = await screen.findByRole("dialog", { name: "Connect Linear" });
  act(() => sendFolder!(origin));
  expect(screen.getByRole("dialog")).toBe(signIn);
  expect(prepare).not.toHaveBeenCalled();

  fireEvent.click(within(signIn).getByRole("button", { name: "Cancel" }));
  const review = await screen.findByRole("dialog", { name: "Add Harbor?" });
  expect(screen.getByRole("dialog")).toBe(review);
  expect(prepare).toHaveBeenCalledExactlyOnceWith(origin);
});

test.each([
  ["notion", "Notion", "sign_in_again"],
  ["atlassian", "Jira and Confluence", "sign_in_again"],
  ["notion", "Notion", "connect"],
  ["notion", "Notion", null],
  ["plugin:harbor-tools:harbor-crm", "Harbor CRM", "sign_in_again"],
] as const)(
  "a failed %s Step offers the recovery carried by the connector result (%s, %s)",
  async (connectorId, name, recovery) => {
    const custom = connectorId.startsWith("plugin:");
    const action = recovery === "connect" ? "Connect" : "Sign in again";
    const connector = {
      id: connectorId,
      name,
      description: "Look up work",
      host: "mcp.example.test",
      opens: "Work the account can open.",
      reads: "Records.",
      asks: "Changes.",
      sign_in: custom ? "api_key" : "browser",
      uses_browser: !custom,
      status: recovery === "connect" ? "disconnected" : "sign_in_again",
      account: null,
    };
    if (custom) {
      vi.mocked(invoke).mockResolvedValueOnce([
        {
          folder: {
            name: "harbor.tools",
            display_name: "Harbor CRM",
            publisher: null,
            version: null,
            warnings: [],
            servers: [
              {
                name: "harbor-crm",
                type: "streamable-http",
                hosts: ["mcp.example.test"],
                sign_in: [],
                sign_in_fields: [],
                tools: { read: {} },
                tickets: null,
                address: "https://mcp.example.test",
                program: null,
              },
            ],
          },
          connectors: { "harbor-crm": { id: connectorId, name } },
          origin: "/fixtures/harbor",
          revision: "approved",
          approval_id: "approved@harbor",
        },
      ]);
    }
    vi.mocked(invoke).mockResolvedValueOnce([connector]);
    const at = "2026-12-29T00:00:00Z";
    const items: TranscriptItem[] = [
      {
        id: "user",
        at,
        kind: "user",
        text: "Read the checklist.",
        delivery: "delivered",
      },
      {
        id: "read",
        at,
        kind: "steps",
        steps: [
          {
            kind: "run",
            state: "failed",
            target: "Launch checklist",
            result: recovery ? "The sign-in ended." : "The service is busy.",
            ticketd: [
              {
                verb: "read",
                words: [
                  { text: "Launch checklist" },
                  { text: "in" },
                  { text: custom ? connectorId : name },
                ],
                connector: connectorId,
                ...(recovery && { recovery }),
              },
            ],
          },
        ],
      },
    ];
    if (custom) {
      items.splice(1, 0, {
        id: "change",
        at,
        kind: "steps",
        steps: [
          {
            kind: "run",
            state: "done",
            target: "Launch checklist",
            ticketd: [
              {
                verb: "change",
                words: [
                  { text: "Launch checklist" },
                  { text: "in" },
                  { text: connectorId },
                ],
                connector: connectorId,
                receipt: {
                  summary: {
                    connector: connectorId,
                    target: "Launch checklist",
                    outcome: "made",
                    link: "https://mcp.example.test/checklist",
                    why: null,
                  },
                  approved_input: null,
                  allowed_at: null,
                },
              },
            ],
          },
        ],
      });
    }
    if (connectorId === "atlassian" && items[1]?.kind === "steps") {
      items.push({ ...items[1], id: "another-read" });
    }
    items.push({
      id: "reply",
      at,
      kind: "response",
      text: "Here is what happened.",
      state: "complete",
    });
    render(
      <ChatClientContext value={createMockChatClient()}>
        <Transcript
          chat={chatState({
            id: `${connectorId}:${recovery}`,
            title: "Launch checklist",
          })}
          items={items}
          parts={turns(items, { activity: "idle", problem: null })}
          actions={{
            saveAsDocument: vi.fn(),
            savePlan: vi.fn(),
            openFile: vi.fn(),
            exportAttachment: vi.fn(),
          }}
        />
      </ChatClientContext>,
    );
    const commands = screen.getByRole("button", {
      name: /^Ran \d commands? · \d failed$/,
    });
    expect(commands.getAttribute("aria-description")).toMatch(
      /worked.*steps?/i,
    );
    expect(commands.getAttribute("aria-expanded")).toBe("false");
    if (recovery) {
      expect(screen.getByRole("button", { name: action })).toBeTruthy();
    }
    fireEvent.click(commands);
    if (!recovery) {
      expect(
        screen.queryByRole("button", { name: "Sign in again" }),
      ).toBeNull();
      expect(screen.getByText("The service is busy.")).toBeTruthy();
      expect(invoke).not.toHaveBeenCalled();
      return;
    }
    expect(
      await screen.findByText(
        recovery === "connect" ? `Connect ${name}` : `Sign in to ${name} again`,
      ),
    ).toBeTruthy();
    if (custom) {
      expect(
        screen.getByRole("button", {
          name: "Read Launch checklist in Harbor CRM, Failed",
        }),
      ).toBeTruthy();
      const receipt = within(
        screen.getByRole("region", { name: "Outside ticketd" }),
      );
      expect(receipt.getByText("Harbor CRM")).toBeTruthy();
      expect(
        receipt.getByRole("link", {
          name: "Open Launch checklist in Harbor CRM",
        }),
      ).toBeTruthy();
    }
    const step = screen.getAllByRole("button", {
      name: `Read Launch checklist in ${name}, Failed`,
    })[0]!;
    fireEvent.click(step);
    expect(screen.getByText("The sign-in ended.")).toBeTruthy();
    expect(screen.getAllByRole("button", { name: action })).toHaveLength(1);
    expect(invoke).not.toHaveBeenCalledWith("list_plugin_connectors");
    fireEvent.click(screen.getByRole("button", { name: action }));
    expect(
      await screen.findByRole("dialog", {
        name:
          recovery === "connect"
            ? `Connect ${name}`
            : `Sign in again to ${name}`,
      }),
    ).toBeTruthy();
    expect(invoke).toHaveBeenCalledWith("list_plugin_connectors");
  },
);

test("only a later successful Step for the same connector clears its recovery", () => {
  const at = "2026-12-29T00:00:00Z";
  const read: Extract<TranscriptItem, { kind: "steps" }> = {
    id: "notion-read",
    at,
    kind: "steps",
    steps: [
      {
        kind: "run",
        state: "failed",
        target: "Launch checklist",
        result: "The sign-in ended.",
        ticketd: [
          {
            verb: "read",
            words: [
              { text: "Launch checklist" },
              { text: "in" },
              { text: "Notion" },
            ],
            connector: "notion",
            recovery: "sign_in_again",
          },
        ],
      },
    ],
  };
  const later: TranscriptItem[] = [
    {
      id: "retry",
      at,
      kind: "user",
      text: "Try the release brief.",
      delivery: "delivered",
    },
    {
      id: "another-connector",
      at,
      kind: "steps",
      steps: [
        {
          kind: "run",
          state: "done",
          target: "Release brief",
          ticketd: [
            {
              verb: "read",
              connector: "linear",
              words: [{ text: "Release brief" }],
            },
          ],
        },
      ],
    },
  ];
  const retry: Extract<TranscriptItem, { kind: "steps" }> = {
    id: "retry-read",
    at,
    kind: "steps",
    steps: [
      {
        kind: "run",
        state: "running",
        target: "Release brief",
        ticketd: [
          {
            verb: "read",
            connector: "notion",
            words: [{ text: "Release brief" }],
          },
        ],
      },
    ],
  };
  const chat = chatState({ id: "retry-recovery", title: "Launch checklist" });
  const client = createMockChatClient();
  const actions = {
    saveAsDocument: vi.fn(),
    savePlan: vi.fn(),
    openFile: vi.fn(),
    exportAttachment: vi.fn(),
  };
  const transcript = (step: (typeof retry.steps)[number]) => {
    const items: TranscriptItem[] = [
      {
        id: "user",
        at,
        kind: "user",
        text: "Read the checklist.",
        delivery: "delivered",
      },
      read,
      {
        id: "reply",
        at,
        kind: "response",
        text: "Notion stopped answering.",
        state: "complete",
      },
      ...later,
      { ...retry, steps: [step] },
    ];
    return (
      <ChatClientContext value={client}>
        <Transcript
          chat={chat}
          items={items}
          parts={turns(items, { activity: "idle", problem: null })}
          actions={actions}
        />
      </ChatClientContext>
    );
  };

  const pending = retry.steps[0]!;
  const view = render(transcript(pending));
  expect(screen.getByRole("button", { name: "Sign in again" })).toBeTruthy();

  view.rerender(transcript({ ...pending, state: "failed" }));
  expect(screen.getByRole("button", { name: "Sign in again" })).toBeTruthy();

  view.rerender(transcript({ ...pending, state: "done" }));
  expect(screen.queryByRole("button", { name: "Sign in again" })).toBeNull();
  const failedCommands = screen.getByRole("button", {
    name: "Ran 1 command · 1 failed",
  });
  expect(failedCommands.getAttribute("aria-description")).toMatch(
    /worked.*1 step/i,
  );
  fireEvent.click(failedCommands);
  const failed = screen.getByRole("button", {
    name: "Read Launch checklist in Notion, Failed",
  });
  fireEvent.click(failed);
  expect(screen.getByText("The sign-in ended.")).toBeTruthy();
});
