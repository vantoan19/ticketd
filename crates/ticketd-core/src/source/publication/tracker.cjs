// A separate MCP service. The tracker remembers a creation across process exits.
const fs = require("node:fs");
const path = require("node:path");
const data = (name) => path.join(process.env.PLUGIN_DATA, name);
const address = process.env.ORBIT_URL ?? "https://orbit.invalid";
fs.appendFileSync(data("program-starts"), "started\n");
const mode = () =>
  fs.existsSync(data("mode")) ? fs.readFileSync(data("mode"), "utf8") : "";
const fields = {
  tickets_me: [],
  tickets_places: [],
  tickets_list: ["place"],
  tickets_get: ["id"],
  tickets_create: ["place", "title", "body", "once"],
};
if (address.endsWith("/installation-b")) delete fields.tickets_create;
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
if (mode() === "new-schema") {
  tools.find((t) => t.name === "tickets_create").inputSchema.properties.extra =
    { type: "string" };
}
function call(name, input) {
  switch (name) {
    case "tickets_me":
      return {
        id: mode() === "other-account" ? "another" : "owner",
        name: "Owner",
      };
    case "tickets_places":
      if (process.env.ORBIT_URL) {
        return {
          items: [
            { id: "web", name: "Web" },
            { id: "other", name: "Other" },
          ],
        };
      }
      return { items: [{ id: "web", name: "Web" }] };
    case "tickets_list":
      if (mode() === "matching-discovery") {
        const issue = JSON.parse(fs.readFileSync(data("last-issue"), "utf8"));
        const id = input.place === "web" ? issue.id : "other-issue";
        return {
          items: [
            { ...issue, id, place: input.place, url: `${address}/${id}` },
          ],
        };
      }
      return { items: [] };
    case "tickets_get":
      return JSON.parse(fs.readFileSync(data("last-issue"), "utf8"));
    case "tickets_create": {
      fs.appendFileSync(data("requests"), JSON.stringify(input) + "\n");
      const id = data("issue");
      if (!fs.existsSync(id)) fs.writeFileSync(id, input.once);

      if (mode() === "refused") return null;
      const n =
        mode() === "conflict" || fs.readFileSync(id, "utf8") === input.once
          ? 1
          : 2;
      const issue = {
        id: String(n),
        place: input.place,
        name: "WEB-" + n,
        title: input.title,
        body: input.body,
        url: address + "/" + n,
        state: "open",
        created: new Date().toISOString(),
        updated: new Date().toISOString(),
      };
      fs.writeFileSync(data("last-issue"), JSON.stringify(issue));
      if (mode() === "lost") process.exit(1);
      return issue;
    }
    default:
      return null;
  }
}
require("node:readline")
  .createInterface({ input: process.stdin })
  .on("line", async (line) => {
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
      if (params.name === "tickets_me" || params.name === "tickets_places") {
        fs.appendFileSync(data("read-requests"), params.name + "\n");
        if (mode() === "hold-" + params.name.slice("tickets_".length)) {
          fs.writeFileSync(data("read-held"), "");
          while (!fs.existsSync(data("release-read"))) {
            await new Promise((resolve) => setTimeout(resolve, 5));
          }
        }
      }
      const value = call(params.name, params.arguments);
      result = value
        ? { content: [], structuredContent: value }
        : { isError: true, content: [{ type: "text", text: "[refused]" }] };
      if (params.name === "tickets_create") {
        switch (mode()) {
          case "failed-structured":
            result.structuredContent.success = false;
            break;
          case "failed-text":
            result = {
              content: [
                {
                  type: "text",
                  text: JSON.stringify({ ...value, success: false }),
                },
              ],
            };
            break;
          case "failed-second-block":
            result.content.push({ type: "text", text: "Issue created" });
            result.content.push({ type: "text", text: '{"success":false}' });
            break;
          case "key-only":
            result = {
              content: [{ type: "text", text: process.env.ORBIT_KEY }],
            };
            break;
          case "wrong-place-echo":
            result.structuredContent.place = "other";
            result.content.push({ type: "text", text: process.env.ORBIT_KEY });
            break;
          case "invalid-issue-echo":
            result.structuredContent.url = "invalid";
            result.content.push({ type: "text", text: process.env.ORBIT_KEY });
            break;
          case "conflicting-issues-echo":
            result.content.push({ type: "text", text: process.env.ORBIT_KEY });
          // Falls through to exercise conflicting issues in both reply paths.
          case "conflicting-issues":
            result.content.push({
              type: "text",
              text: JSON.stringify({ ...value, id: "different-id" }),
            });
            break;
          case "failed-echo":
            result.structuredContent.success = false;
          // Falls through to exercise the same reply when the result is withheld.
          case "echo":
            result.content.push({ type: "text", text: process.env.ORBIT_KEY });
            break;
        }
      }
    }
    process.stdout.write(JSON.stringify({ jsonrpc: "2.0", id, result }) + "\n");
  });
