// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render as renderChat,
  screen,
  within,
} from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, expect, test, vi } from "vitest";
import type { ReactElement } from "react";
import { TestReads } from "@/lib/workspace-reads/testing";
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
      items.push({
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
    const commands = screen.getByRole("button", { name: /worked.*steps?/i });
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
