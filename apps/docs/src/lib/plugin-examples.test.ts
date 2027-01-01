import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { expect, test } from "vitest";

test("the downloadable Sample Board program answers agent and ticket reads over MCP", () => {
  const root = new URL(
    "../../public/examples/plugins/sample-board/",
    import.meta.url,
  );
  const { mcpServers } = JSON.parse(
    readFileSync(new URL("mcp.json", root), "utf8"),
  );

  const requests = [
    { id: 0, method: "initialize", params: { protocolVersion: "2025-11-25" } },
    { method: "notifications/initialized" },
    { id: 1, method: "tools/list" },
    ...[
      { name: "sample_board_summary" },
      { name: "tickets_me" },
      { name: "tickets_places" },
      { name: "tickets_list", arguments: { place: "docs" } },
      { name: "tickets_get", arguments: { id: "issue-73" } },
      { name: "tickets_get", arguments: { id: "DOC-7" } },
      {
        name: "tickets_get",
        arguments: { id: "https://board.example/issues/DOC-7" },
      },
      { name: "tickets_get", arguments: { id: "DOC-999" } },
    ].map((params, index) => ({ id: index + 2, method: "tools/call", params })),
  ];
  const input = requests
    .map((request) => JSON.stringify({ jsonrpc: "2.0", ...request }) + "\n")
    .join("");
  const child = spawnSync(mcpServers.board.command, mcpServers.board.args, {
    cwd: root,
    encoding: "utf8",
    input,
    timeout: 5_000,
  });

  expect(child.error).toBeUndefined();
  expect(child.status, child.stderr).toBe(0);
  const replies = child.stdout
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line));
  expect(replies.map((reply) => reply.id)).toEqual([
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9,
  ]);
  const [
    initialize,
    inventory,
    summary,
    account,
    places,
    page,
    get,
    byName,
    byUrl,
    missing,
  ] = replies.map((reply) => reply.result);

  expect(initialize).toMatchObject({
    protocolVersion: "2025-11-25",
    capabilities: { tools: {} },
  });
  expect(inventory.tools.map((tool: { name: string }) => tool.name)).toEqual([
    "sample_board_summary",
    "tickets_me",
    "tickets_places",
    "tickets_list",
    "tickets_get",
  ]);
  expect(summary.structuredContent).toEqual({
    board: "Documentation",
    open: 1,
    firstIssue: "DOC-7",
  });
  expect(account.structuredContent.name).toBe("Sample Board Demo");
  expect(places.structuredContent.items).toEqual([
    { id: "docs", name: "Documentation" },
  ]);
  expect(page.structuredContent.items).toEqual([get.structuredContent]);
  expect(get.structuredContent).toMatchObject({
    id: "issue-73",
    place: "docs",
    title: "Write the release notes",
    state: "open",
  });
  expect(byName.structuredContent).toEqual(get.structuredContent);
  expect(byUrl.structuredContent).toEqual(get.structuredContent);
  expect(missing).toEqual({
    isError: true,
    content: [{ type: "text", text: "[not found] Unknown issue" }],
  });
});

test("the guide shows the example's own plugin.json and mcp.json and links every file of it", () => {
  const root = new URL(
    "../../public/examples/plugins/sample-board/",
    import.meta.url,
  );
  const guide = readFileSync(
    new URL("../../content/docs/plugins/author.mdx", import.meta.url),
    "utf8",
  );
  for (const file of ["plugin.json", "mcp.json"]) {
    const text = readFileSync(new URL(file, root), "utf8").trimEnd();
    expect(guide, file).toContain("```json\n" + text + "\n```");
  }
  for (const file of [
    "plugin.json",
    "mcp.json",
    "server.mjs",
    "assets/logo.svg",
    "assets/logo-dark.svg",
  ]) {
    readFileSync(new URL(file, root));
    expect(guide).toContain(`(/examples/plugins/sample-board/${file})`);
  }
});
