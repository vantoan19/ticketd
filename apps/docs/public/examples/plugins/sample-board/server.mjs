import { createInterface } from "node:readline";

const board = { id: "docs", name: "Documentation" };
const account = { id: "demo-1", name: "Sample Board Demo" };
const issue = {
  id: "issue-73",
  place: board.id,
  name: "DOC-7",
  title: "Write the release notes",
  url: "https://board.example/issues/DOC-7",
  state: "open",
  created: "2026-01-01T12:00:00Z",
  updated: "2026-01-02T12:00:00Z",
  body: "Summarize the changes in the next release.",
};

function readTool(name, description, required = []) {
  return {
    name,
    description,
    inputSchema: {
      type: "object",
      properties: Object.fromEntries(
        required.map((field) => [field, { type: "string" }]),
      ),
      required,
    },
    annotations: { readOnlyHint: true },
  };
}

const tools = [
  readTool("sample_board_summary", "Summarize the sample board"),
  readTool("tickets_me", "Return the sample account"),
  readTool("tickets_places", "List visible boards"),
  readTool("tickets_list", "List open issues on a board", ["place"]),
  readTool("tickets_get", "Read an issue by ID, name or URL", ["id"]),
];

function answerTool(name, input) {
  switch (name) {
    case "sample_board_summary":
      return { board: board.name, open: 1, firstIssue: issue.name };
    case "tickets_me":
      return account;
    case "tickets_places":
      return { items: [board] };
    case "tickets_list":
      if (input.place === board.id) return { items: [issue] };
      throw new Error("[not found] Unknown board");
    case "tickets_get":
      if ([issue.id, issue.name, issue.url].includes(input.id)) return issue;
      throw new Error("[not found] Unknown issue");
    default:
      throw new Error("[refused] Unknown tool");
  }
}

function send(id, response) {
  process.stdout.write(
    JSON.stringify({ jsonrpc: "2.0", id, ...response }) + "\n",
  );
}

const lines = createInterface({ input: process.stdin, crlfDelay: Infinity });
for await (const line of lines) {
  const { id, method, params } = JSON.parse(line);
  if (id === undefined) continue;

  switch (method) {
    case "initialize":
      send(id, {
        result: {
          protocolVersion: "2025-11-25",
          capabilities: { tools: {} },
          serverInfo: { name: "sample-board", version: "1.0.0" },
        },
      });
      break;
    case "ping":
      send(id, { result: {} });
      break;
    case "tools/list":
      send(id, { result: { tools } });
      break;
    case "tools/call":
      try {
        const structuredContent = answerTool(
          params.name,
          params.arguments ?? {},
        );
        send(id, { result: { content: [], structuredContent } });
      } catch (error) {
        send(id, {
          result: {
            isError: true,
            content: [{ type: "text", text: error.message }],
          },
        });
      }
      break;
    default:
      send(id, { error: { code: -32601, message: "Unknown method" } });
  }
}
