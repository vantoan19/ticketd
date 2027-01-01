// @vitest-environment jsdom
import { invoke } from "@tauri-apps/api/core";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import type { ComponentProps } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { ChatRequestsContext } from "@/features/chats/chat-contexts";
import type { RecentConnectorCall } from "@/lib/api/bindings/RecentConnectorCall";
import type { ConnectorToolSetting, PluginConnector } from "@/lib/api/plugins";
import { TestReads } from "@/lib/workspace-reads/testing";
import { ConnectorDetails } from "./ConnectorDetails";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
// A date in words gets its year once that year is over.
beforeEach(() => {
  vi.useFakeTimers({
    toFake: ["Date"],
    now: new Date("2026-12-31T12:00:00Z"),
  });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.resetAllMocks();
});

const notion: PluginConnector = {
  id: "notion",
  name: "Notion",
  description: "Pages, databases, and comments.",
  host: "mcp.notion.com",
  opens: "A Notion workspace",
  reads: "Pages",
  asks: "Changes",
  sign_in: "browser",
  uses_browser: true,
  status: "connected",
  account: { name: "Sample Person", details: "Sample Studio" },
};

function readTool(
  tool: string,
  choice: ConnectorToolSetting["choice"] = "allow",
  connector = "notion",
): ConnectorToolSetting {
  return {
    connector,
    tool,
    kind: "read",
    revision: "f4beea9b-038b-4cd0-a3b6-3591f68b0001",
    description: tool,
    choice,
    review: null,
    always_at: null,
    service_changed: false,
  };
}

function mockTools(
  initial: ConnectorToolSetting[],
  calls: RecentConnectorCall[] = [],
) {
  let tools = initial;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    switch (command) {
      case "list_recent_connector_calls":
        return calls;
      case "list_connector_tool_settings":
        return tools;
      case "choose_connector_tool_settings": {
        const { kind, choice, tool } = args as {
          kind: ConnectorToolSetting["kind"];
          choice: ConnectorToolSetting["choice"];
          tool: { tool: string } | null;
        };
        tools = tools.map((setting) =>
          setting.kind === kind && (!tool || setting.tool === tool.tool)
            ? { ...setting, choice, review: null }
            : setting,
        );
        return tools;
      }
      default:
        throw new Error(`Unexpected command ${command}`);
    }
  });
}

function renderDetails(
  connector = notion,
  requestChat = vi.fn(),
  props: Partial<ComponentProps<typeof ConnectorDetails>> = {},
) {
  return render(
    <ChatRequestsContext
      value={{ openRequest: null, chatRequest: null, requestChat }}
    >
      <ConnectorDetails
        connector={connector}
        directoryFailure={null}
        onBack={() => {}}
        onRefresh={async () => {}}
        onReconnect={() => {}}
        onDisconnected={() => {}}
        {...props}
      />
    </ChatRequestsContext>,
    { wrapper: TestReads },
  );
}

test("a kind of tool lists what it does in words, open or closed", async () => {
  mockTools([
    { ...readTool("notion-fetch"), description: "Read a page" },
    {
      ...readTool("notion-query-data-sources"),
      description: "Read a database",
    },
  ]);
  renderDetails();

  const read = await screen.findByRole("button", { name: "Read" });
  expect(
    screen.getByRole("button", {
      name: "Read",
      description: "Read a page, read a database",
    }),
  ).toBe(read);

  fireEvent.click(read);
  expect(
    screen.getByRole("radiogroup", { name: "Read a database" }),
  ).toBeTruthy();
});

test("a plugin's connector names its host once and leads to its plugin", async () => {
  const host = "mcp.sentry.example";
  const onOpenPlugin = vi.fn();
  mockTools([]);
  renderDetails(
    {
      ...notion,
      id: "sentry/mcp",
      name: "Sentry",
      host,
      plugin_name: "sentry",
      plugin_display_name: "Sentry Tools",
      server_name: "sentry-mcp",
      sign_in: "api_key",
      uses_browser: false,
      sign_in_fields: [
        { key: "token", title: "Token", secret: true, help: null },
      ],
      account: { name: host, details: `https://${host}/mcp` },
      signed_in_at: "2026-12-20T12:00:00Z",
    },
    vi.fn(),
    { onOpenPlugin },
  );

  await screen.findByText("No tools are available.");
  // A host is not an account, so the line under the title doesn't repeat it.
  expect(screen.getAllByText(host)).toHaveLength(1);
  const details = within(screen.getByRole("region", { name: "Details" }));
  expect(details.getByText(host)).toBeTruthy();
  expect(details.getByText("Dec 20, with a token")).toBeTruthy();
  fireEvent.click(details.getByRole("button", { name: "Sentry Tools" }));
  expect(onOpenPlugin).toHaveBeenCalledOnce();
});

test("a connector's page says who is signed in, since when and how", async () => {
  mockTools([]);
  renderDetails({ ...notion, signed_in_at: "2026-12-02T12:00:00Z" });

  await screen.findByText("No tools are available.");
  expect(screen.getByText("Sample Studio · Sample Person")).toBeTruthy();
  const details = within(screen.getByRole("region", { name: "Details" }));
  expect(details.getByText("Dec 2, in your browser")).toBeTruthy();
  expect(details.getByText("ticketd")).toBeTruthy();
});

test("an ended sign-in says when the service ended it and offers one next step", async () => {
  mockTools([]);
  const onReconnect = vi.fn();
  renderDetails(
    {
      ...notion,
      id: "atlassian",
      name: "Jira and Confluence",
      status: "sign_in_again",
      sign_in_ended_at: "2026-12-25T12:00:00Z",
    },
    vi.fn(),
    { onReconnect },
  );

  await screen.findByText("No tools are available.");
  expect(
    screen.getByText(
      "Atlassian ended this sign-in on Dec 25. Agents can’t use it until you sign in again.",
    ),
  ).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: /^Open Jira and Confluence/ }),
  ).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Sign in again" }));
  expect(onReconnect).toHaveBeenCalledOnce();
});

const jira: PluginConnector = {
  ...notion,
  id: "atlassian",
  name: "Jira and Confluence",
};

test("a tool the service changed says so, counts them and offers one next step", async () => {
  mockTools([
    {
      ...readTool("getJiraIssue", "allow", "atlassian"),
      service_changed: true,
    },
    readTool("searchJiraIssuesUsingJql", "allow", "atlassian"),
  ]);
  const onReconnect = vi.fn();
  renderDetails(jira, vi.fn(), { onReconnect });

  expect(
    await screen.findByText(
      "Atlassian changed 1 tool. Agents can’t use it until you connect again.",
    ),
  ).toBeTruthy();
  expect(screen.queryByText(/ended this sign-in/)).toBeNull();
  expect(
    screen.queryByRole("button", { name: /^Open Jira and Confluence/ }),
  ).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Connect again" }));
  expect(onReconnect).toHaveBeenCalledOnce();

  fireEvent.click(screen.getByRole("button", { name: "Read" }));
  expect(
    screen.getByText("Atlassian changed this tool. Connect again to use it."),
  ).toBeTruthy();
  expect(screen.getAllByText(/changed this tool/)).toHaveLength(1);
});

test("a sign-in that lasts for this session gets the notice and the row too", async () => {
  mockTools([
    {
      ...readTool("getJiraIssue", "allow", "atlassian"),
      service_changed: true,
    },
  ]);
  renderDetails({ ...jira, status: "session_only" });

  expect(
    await screen.findByText(
      "Atlassian changed 1 tool. Agents can’t use it until you connect again.",
    ),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Read" }));
  expect(
    screen.getByText("Atlassian changed this tool. Connect again to use it."),
  ).toBeTruthy();
});

test("several changed tools are counted and named as them", async () => {
  mockTools(
    ["getJiraIssue", "searchJiraIssuesUsingJql"].map((tool) => ({
      ...readTool(tool, "allow", "atlassian"),
      service_changed: true,
    })),
  );
  renderDetails(jira);

  expect(
    await screen.findByText(
      "Atlassian changed 2 tools. Agents can’t use them until you connect again.",
    ),
  ).toBeTruthy();
});

test("an ended sign-in comes first and the changed tools add no second notice", async () => {
  mockTools([
    {
      ...readTool("getJiraIssue", "allow", "atlassian"),
      service_changed: true,
    },
  ]);
  renderDetails({
    ...jira,
    status: "sign_in_again",
    sign_in_ended_at: "2026-12-25T12:00:00Z",
  });

  await screen.findByText(/Atlassian ended this sign-in on Dec 25/);
  expect(screen.queryByText(/changed 1 tool/)).toBeNull();
  expect(screen.queryByRole("button", { name: "Connect again" })).toBeNull();
  expect(screen.getByRole("button", { name: "Sign in again" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Read" }));
  expect(screen.queryByText(/Connect again to use it/)).toBeNull();
});

test("after connecting again the notice is gone and the tool waits for a choice as before", async () => {
  mockTools([
    {
      ...readTool("getJiraIssue", "block", "atlassian"),
      review: "changed",
    },
  ]);
  renderDetails(jira);

  await screen.findByRole("button", { name: "Read" });
  expect(screen.queryByText(/changed 1 tool/)).toBeNull();
  expect(screen.queryByRole("button", { name: "Connect again" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Read" }));
  expect(
    screen.getByText("This tool changed. Blocked until you choose."),
  ).toBeTruthy();
});

test("a plugin a person added shows the same notice with its own name", async () => {
  mockTools([
    {
      ...readTool("print_job", "allow", "plugin:printers:jobs"),
      service_changed: true,
    },
  ]);
  renderDetails({
    ...notion,
    id: "plugin:printers:jobs" as PluginConnector["id"],
    name: "Print jobs",
  });

  expect(
    await screen.findByText(
      "Print jobs changed 1 tool. Agents can’t use it until you connect again.",
    ),
  ).toBeTruthy();
});

test("Disconnect asks first, says what stays, and reports the updated connector", async () => {
  const updated = { ...notion, id: "linear", status: "disconnected" };
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "disconnect_plugin_connector" ? updated : [],
  );
  const onDisconnected = vi.fn();
  renderDetails({ ...notion, id: "linear", name: "Linear" }, vi.fn(), {
    onDisconnected,
    ticketSource: {
      tickets: "Linear issues",
      name: "Linear",
      description: "3 teams",
      open: vi.fn(),
    },
  });

  await screen.findByText("No tools are available.");
  fireEvent.click(screen.getByRole("button", { name: "Disconnect…" }));
  const question = within(
    await screen.findByRole("alertdialog", { name: "Disconnect Linear?" }),
  );
  expect(
    question.getByText(
      "Agents can’t use it anymore, and your choices above are forgotten. Tickets from Linear keep coming in.",
    ),
  ).toBeTruthy();
  expect(invoke).not.toHaveBeenCalledWith(
    "disconnect_plugin_connector",
    expect.anything(),
  );
  fireEvent.click(question.getByRole("button", { name: "Disconnect" }));
  await waitFor(() => expect(onDisconnected).toHaveBeenCalledWith(updated));
  expect(invoke).toHaveBeenCalledWith("disconnect_plugin_connector", {
    connectorId: "linear",
  });
});

test("a recent activity row opens the archived Chat from its named control or row", async () => {
  const chatId = "f4beea9b-038b-4cd0-a3b6-3591f68b0002";
  const startedAt = "2026-12-24T09:00:00Z";
  mockTools(
    [readTool("notion-fetch")],
    [
      {
        id: "f4beea9b-038b-4cd0-a3b6-3591f68b0003",
        tool: "notion-fetch",
        // Even if today's tool reads, this request would have changed data.
        kind: "change",
        started_at: startedAt,
        chat_id: chatId,
        chat_title: "Preview print sizes",
        archived: true,
        harness: "codex",
        summary: {
          connector: "notion",
          target: "“Print sizes”",
          outcome: "declined",
          link: null,
          why: null,
        },
      },
    ],
  );
  const requestChat = vi.fn();
  renderDetails(notion, requestChat);

  const list = within(
    await screen.findByRole("list", { name: "Recent calls" }),
  );
  const row = list.getByRole("listitem");
  const button = within(row).getByRole("button", {
    name: "Open Chat Preview print sizes",
  });
  // A change that was declined never happened, so it isn't "Changed".
  expect(within(row).getByText("Change “Print sizes”")).toBeTruthy();
  expect(within(row).getByText("Declined")).toBeTruthy();
  expect(row.querySelector('[data-glyph="Pencil"]')).toBeTruthy();
  expect(row.querySelector("time")?.dateTime).toBe(startedAt);
  fireEvent.click(button);
  fireEvent.click(row);
  expect(requestChat.mock.calls).toEqual([
    [{ kind: "open", chatId, retention: "archived" }],
    [{ kind: "open", chatId, retention: "archived" }],
  ]);
});
