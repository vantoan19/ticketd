// @vitest-environment jsdom
import { invoke } from "@tauri-apps/api/core";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ChatRequestsContext } from "@/features/chats/chat-contexts";
import type { RecentConnectorCall } from "@/lib/api/bindings/RecentConnectorCall";
import type { ConnectorToolSetting, PluginConnector } from "@/lib/api/plugins";
import { TestReads } from "@/lib/workspace-reads/testing";
import { ConnectorDetails } from "./ConnectorDetails";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
afterEach(() => {
  cleanup();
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

function renderDetails(connector = notion, requestChat = vi.fn()) {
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
        onDisconnect={() => {}}
      />
    </ChatRequestsContext>,
    { wrapper: TestReads },
  );
}

test("Chat examples require every read they use and follow saved tool choices", async () => {
  mockTools([
    readTool("notion-search", "ask"),
    readTool("notion-fetch", "block"),
    {
      ...readTool("notion-get-comments", "block"),
      review: "new",
    },
    { ...readTool("notion-create-pages"), kind: "change" },
  ]);
  renderDetails();

  const examples = within(
    await screen.findByRole("region", { name: "Try in a Chat" }),
  );
  expect(
    examples.getByText("Find the Notion brief for this project."),
  ).toBeTruthy();
  expect(examples.queryAllByText(/Summarize|Draft/)).toHaveLength(0);

  fireEvent.click(screen.getByRole("button", { name: "Read" }));
  const fetch = within(
    screen.getByRole("radiogroup", { name: "Notion-fetch" }),
  );
  fireEvent.click(fetch.getByRole("radio", { name: "Allow" }));
  expect(
    await screen.findByText("Summarize a Notion page from its link."),
  ).toBeTruthy();
  expect(
    screen.queryByText(
      "Summarize a Notion page and its comments from its link.",
    ),
  ).toBeNull();

  const comments = within(
    screen.getByRole("radiogroup", { name: "Notion-get-comments" }),
  );
  fireEvent.click(comments.getByRole("radio", { name: "Ask" }));
  expect(
    await screen.findByText(
      "Summarize a Notion page and its comments from its link.",
    ),
  ).toBeTruthy();

  fireEvent.click(fetch.getByRole("radio", { name: "Block" }));
  const search = within(
    screen.getByRole("radiogroup", { name: "Notion-search" }),
  );
  await fetch.findByRole("radio", { name: "Block", checked: true });
  expect(
    screen.queryByText(
      "Summarize a Notion page and its comments from its link.",
    ),
  ).toBeNull();
  fireEvent.click(search.getByRole("radio", { name: "Block" }));
  await search.findByRole("radio", { name: "Block", checked: true });
  fireEvent.click(comments.getByRole("radio", { name: "Block" }));
  await comments.findByRole("radio", { name: "Block", checked: true });
  expect(screen.queryByRole("region", { name: "Try in a Chat" })).toBeNull();
});

test("collapsed Notion reads show reviewed descriptions and expanded controls keep tool names", async () => {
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
      description: "Read a page and Read a database",
    }),
  ).toBe(read);

  fireEvent.click(read);
  expect(
    screen.getByRole("radiogroup", { name: "Notion-query-data-sources" }),
  ).toBeTruthy();
});

test("unrecognized reads and available writes do not produce examples", async () => {
  mockTools([
    readTool("list_pages"),
    { ...readTool("notion-create-pages"), kind: "change" },
  ]);
  renderDetails();

  await screen.findByRole("button", { name: "Read" });
  expect(screen.queryByRole("region", { name: "Try in a Chat" })).toBeNull();
});

test.each([
  ["linear", "list_issues", "List recent Linear issues."],
  ["linear", "ListIssues", "List recent Linear issues."],
  [
    "atlassian",
    "searchJiraIssuesUsingJql",
    "Find Jira issues about keyboard shortcuts.",
  ],
])(
  "a lone %s tool (%s) shows only the example it supports",
  async (id, tool, prompt) => {
    mockTools([readTool(tool, "allow", id)]);
    renderDetails({ ...notion, id });

    const examples = within(
      await screen.findByRole("region", { name: "Try in a Chat" }),
    );
    expect(examples.getByText(prompt)).toBeTruthy();
    expect(examples.queryByText(/Summarize|Confluence/)).toBeNull();
  },
);

test("hosted folder details name the host and server URL", async () => {
  const host = "mcp.sentry.example";
  const url = `https://${host}/mcp`;
  mockTools([]);
  renderDetails({
    ...notion,
    id: "sentry/mcp",
    name: "Sentry",
    host,
    plugin_name: "sentry",
    server_name: "sentry-mcp",
    sign_in: "api_key",
    uses_browser: false,
    account: { name: host, details: url },
  });

  await screen.findByText("No tools are available.");
  const details = within(screen.getByRole("region", { name: "Details" }));
  expect(details.getByText("Connects to")).toBeTruthy();
  expect(details.getAllByText(host)).toHaveLength(1);
  expect(details.getByText("Server URL").parentElement?.textContent).toBe(
    `Server URL${url}`,
  );
  expect(details.queryByText("Account")).toBeNull();
  expect(details.queryByText("Workspace")).toBeNull();
});

test("a verified Notion account and workspace keep their labels", async () => {
  mockTools([]);
  renderDetails();

  await screen.findByText("No tools are available.");
  const details = within(screen.getByRole("region", { name: "Details" }));
  expect(details.getByText("Account").parentElement?.textContent).toBe(
    "AccountSample Person",
  );
  expect(details.getByText("Workspace").parentElement?.textContent).toBe(
    "WorkspaceSample Studio",
  );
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
        summary: {
          connector: "notion",
          target: "Print sizes",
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
