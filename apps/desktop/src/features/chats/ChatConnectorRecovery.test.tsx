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
import { ChatClientContext } from "./client";
import { chatState, createMockChatClient } from "./mock-client";
import { turns, type TranscriptItem } from "./model";
import { Transcript } from "./Transcript";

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

test.each([
  ["notion", "Notion", "sign_in_again"],
  ["atlassian", "Jira and Confluence", "sign_in_again"],
  ["notion", "Notion", null],
] as const)(
  "a failed %s Step offers the recovery carried by the connector result (%s, %s)",
  async (connectorId, name, recovery) => {
    const connector = {
      id: connectorId,
      name,
      description: "Look up work",
      host: "mcp.example.test",
      opens: "Work the account can open.",
      reads: "Records.",
      asks: "Changes.",
      sign_in: "browser",
      uses_browser: true,
      status: "sign_in_again",
      account: null,
    };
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
                  { text: name },
                ],
                connector: connectorId,
                ...(recovery && { recovery }),
              },
            ],
          },
        ],
      },
    ];
    render(
      <ChatClientContext value={createMockChatClient()}>
        <Transcript
          chat={chatState({ id: "chat", title: "Launch checklist" })}
          items={items}
          parts={turns(items, { activity: "idle", problem: null })}
          actions={{
            saveAsDocument: vi.fn(),
            savePlan: vi.fn(),
            openFile: vi.fn(),
            exportAttachment: vi.fn(),
          }}
          alwaysOpenTurns
        />
      </ChatClientContext>,
    );
    const commands = screen.getByRole("button", { name: /ran 1 command/i });
    if (commands.getAttribute("aria-expanded") === "false")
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
      screen.getByText(`Agents can use ${name} again after you sign in.`),
    ).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Sign in again" }));
    expect(
      await screen.findByRole("dialog", { name: `Sign in again to ${name}` }),
    ).toBeTruthy();
    expect(invoke).toHaveBeenCalledWith("list_plugin_connectors");
  },
);
