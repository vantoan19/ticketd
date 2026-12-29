// A separate MCP service. The tracker remembers a creation across process exits.
const fs = require("node:fs");
const path = require("node:path");
const data = (name) => path.join(process.env.PLUGIN_DATA, name);
const mode = () =>
  fs.existsSync(data("mode")) ? fs.readFileSync(data("mode"), "utf8") : "";
const fields = {
  tickets_me: [],
  tickets_places: [],
  tickets_list: ["place"],
  tickets_get: ["id"],
  tickets_create: ["place", "title", "body", "once"],
};
const tools = Object.entries(fields).map(([name, required]) => ({
  name,
  inputSchema: {
    type: "object",
    required,
    properties: Object.fromEntries(
      required.map((key) => [key, { type: "string" }]),
    ),
  },
  annotations: { idempotentHint: mode() !== "no-promise" },
}));
function call(name, input) {
  switch (name) {
    case "tickets_me":
      return { id: "owner", name: "Owner" };
    case "tickets_places":
      return { items: [{ id: "web", name: "Web" }] };
    case "tickets_list":
      return { items: [] };
    case "tickets_create": {
      fs.appendFileSync(data("requests"), JSON.stringify(input) + "\n");
      const id = data("issue");
      if (!fs.existsSync(id)) fs.writeFileSync(id, input.once);
      if (mode() === "lost") process.exit(1);
      if (mode() === "refused") return null;
      const n = fs.readFileSync(id, "utf8") === input.once ? 1 : 2;
      return {
        id: String(n),
        place: input.place,
        name: "WEB-" + n,
        title: input.title,
        body: input.body,
        url: "https://orbit.invalid/" + n,
        state: "open",
        created: "2025-01-01T00:00:00Z",
        updated: "2025-01-01T00:00:00Z",
      };
    }
    default:
      return null;
  }
}
require("node:readline")
  .createInterface({ input: process.stdin })
  .on("line", (line) => {
    const { id, method, params } = JSON.parse(line);
    if (id == null) return;
    let result;
    if (method === "initialize")
      result = {
        protocolVersion: "2024-11-05",
        capabilities: { tools: {} },
        serverInfo: { name: "Orbit", version: "1" },
      };
    if (method === "tools/list") result = { tools };
    if (method === "tools/call") {
      const value = call(params.name, params.arguments);
      result = value
        ? { content: [], structuredContent: value }
        : { isError: true, content: [{ type: "text", text: "[refused]" }] };
    }
    process.stdout.write(JSON.stringify({ jsonrpc: "2.0", id, result }) + "\n");
  });
