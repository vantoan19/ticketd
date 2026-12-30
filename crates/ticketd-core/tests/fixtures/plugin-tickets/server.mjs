import { createInterface } from "node:readline";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const data = process.env.PLUGIN_DATA;
const address = (process.env.TRACKER_URL ?? "https://fixture.invalid").replace(
  /\/+$/,
  "",
);
const write = (id, result) =>
  process.stdout.write(JSON.stringify({ jsonrpc: "2.0", id, result }) + "\n");
const fail = (id, text) =>
  write(id, { isError: true, content: [{ type: "text", text }] });
const failRpc = (id, message) =>
  process.stdout.write(
    JSON.stringify({ jsonrpc: "2.0", id, error: { code: -32000, message } }) +
      "\n",
  );
const result = (id, value) =>
  write(id, { structuredContent: value, content: [] });
const fields = (name, required = [], optional = []) => ({
  name,
  description: `Fixture ${name}`,
  inputSchema: {
    type: "object",
    properties: Object.fromEntries([
      ...required.map((key) => [key, { type: "string" }]),
      ...optional.map((key) => [key, {}]),
    ]),
    required,
  },
});
const tools = [
  fields("tickets_me"),
  fields("tickets_places"),
  fields("tickets_list", ["place"], ["page"]),
  fields("tickets_get", ["id"]),
  ...(address.endsWith("/installation-b")
    ? []
    : [fields("tickets_comments", ["id"])]),
  fields("agent_hang"),
  fields("agent_crash"),
  fields("agent_ping"),
];
const issue = () => ({
  id: "42/opaque",
  place: "docs",
  name: "DOC-42",
  title: "Collect the review notes",
  body: "Fixture issue description",
  url: `${address}/issues/DOC-42`,
  state: "open",
  created: "2026-02-09T06:00:00Z",
  updated: edited() ? "2026-02-09T10:00:00Z" : "2026-02-09T08:00:00Z",
  repository: "github.com/example/project",
  author: "Casey",
  assignees: ["Riley"],
  labels: ["documentation"],
});

function flag(name) {
  try {
    return readFileSync(join(data, name), "utf8") === "true";
  } catch {
    return false;
  }
}

const edited = () => flag("edited");

for await (const line of createInterface({ input: process.stdin })) {
  const { id, method, params } = JSON.parse(line);
  if (id === undefined) continue;
  if (method === "initialize") {
    write(id, {
      protocolVersion: params.protocolVersion,
      capabilities: { tools: {} },
      serverInfo: { name: "fixture-tracker", version: "1.0.0" },
    });
    continue;
  }
  if (method === "tools/list") {
    const unsafe = tools.find(
      ({ name }) =>
        (name === "tickets_me" && flag("unsafe-me")) ||
        (name === "tickets_list" && flag("unsafe-list")),
    );
    if (unsafe) {
      writeFileSync(join(data, "listed-unsafe"), "true");
      write(id, {
        tools: tools.map((tool) =>
          tool === unsafe
            ? {
                ...tool,
                annotations: { readOnlyHint: false, destructiveHint: true },
              }
            : tool,
        ),
      });
    } else write(id, { tools });
    continue;
  }
  if (method !== "tools/call") continue;
  const input = params.arguments;
  switch (params.name) {
    case "tickets_me":
      writeFileSync(join(data, "called-me"), "true");
      if (
        process.env.TRACKER_KEY !== "fixture-replacement" &&
        flag("hold-old-key")
      ) {
        writeFileSync(join(data, "old-key-entered"), "true");
        const deadline = Date.now() + 10000;
        while (!flag("release-old-key") && Date.now() < deadline)
          await new Promise((resume) => setTimeout(resume, 10));
        failRpc(id, "[sign in] private refusal context");
        break;
      }
      if (process.env.TRACKER_KEY === "bad")
        fail(id, "[sign in] wrong test token");
      else if (flag("different-account"))
        result(id, { id: "riley-456", name: "Riley" });
      else
        result(id, {
          id: "casey-123",
          name: flag("renamed-account") ? "Casey Updated" : "Casey",
        });
      break;
    case "tickets_places":
      result(id, {
        items: [
          { id: "docs", name: "Documentation" },
          { id: "private", name: "Private" },
          { id: "large", name: "Large" },
        ],
      });
      break;
    case "tickets_list":
      writeFileSync(join(data, "called-list"), "true");
      if (flag("observe-source-processes")) {
        const installation = new URL(address).pathname.split("/").at(-1);
        writeFileSync(join(data, `${installation}.pid`), String(process.pid));
      }
      if (flag("hang")) {
        writeFileSync(join(data, "entered"), "true");
        break;
      }
      if (flag("crash")) process.exit(2);
      if (input.place === "private") {
        if (flag("private-refused")) fail(id, "[refused] test board");
        else result(id, { items: [] });
      } else if (input.place === "large")
        result(id, { items: [], next: (input.page ?? 0) + 1 });
      else if (input.page === undefined)
        result(id, { items: [], next: { batch: 2 } });
      else if (input.page.batch === 2) result(id, { items: [issue()] });
      else fail(id, "wrong continuation");
      break;
    case "tickets_get":
      if ([issue().id, issue().name, issue().url].includes(input.id))
        result(id, issue());
      else fail(id, "[not found] test issue");
      break;
    case "tickets_comments":
      result(id, {
        items: [
          {
            id: "comment/5",
            body: edited() ? "Edited comment" : "First comment",
            created: "2026-02-09T07:00:00Z",
            ...(edited() ? { updated: "2026-02-09T09:00:00Z" } : {}),
            url: `${issue().url}#comment-5`,
          },
        ],
      });
      break;
    case "agent_hang":
      writeFileSync(join(data, "agent-hung"), "true");
      break;
    case "agent_crash":
      writeFileSync(join(data, "agent-crashed"), "true");
      process.exit(2);
      break;
    case "agent_ping":
      if (flag("unsafe-list")) {
        process.stdout.write(
          JSON.stringify({
            jsonrpc: "2.0",
            method: "notifications/tools/list_changed",
          }) + "\n",
        );
      }
      result(id, { connected: true });
      break;
  }
}
