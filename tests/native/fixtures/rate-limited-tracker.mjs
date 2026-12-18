import { existsSync, readFileSync, writeFileSync } from "node:fs";
import process from "node:process";
import { createInterface } from "node:readline";
import { URL } from "node:url";

const attempts = new URL("./attempt-count", import.meta.url);
const description = {
  provider: "rate-limited-tracker",
  name: "Rate Limited Tracker",
  contract_version: 2,
  capabilities: ["discover", "fetch"],
  schema: { fields: [] },
  presentation: {},
};

for await (const line of createInterface({
  input: process.stdin,
  crlfDelay: Infinity,
})) {
  if (!line.trim()) continue;
  const { id, method } = JSON.parse(line);
  const response = { jsonrpc: "2.0", id };
  switch (method) {
    case "describe":
      response.result = {
        contract_versions: [2],
        contract_version: 2,
        version: "0.1.0",
        description,
      };
      break;
    case "check_connection":
      response.result = {
        connection: { account: "smoke", site: "" },
        derived: {
          partitions: [""],
          discovery_scope: "",
          publication: { destinations: [], case_insensitive: false },
        },
      };
      break;
    case "validate":
    case "options":
      response.result = [];
      break;
    case "discover": {
      const attempt = existsSync(attempts)
        ? Number(readFileSync(attempts, "utf8")) + 1
        : 1;
      writeFileSync(attempts, String(attempt));
      if (attempt === 2) {
        response.error = {
          code: -32000,
          message: "Too many requests",
          data: {
            code: "rate_limited",
            class: "transient",
            message: "Synthetic rate limit",
            retry_after_secs: 3600,
          },
        };
      } else {
        response.result = { issues: [], next_cursor: null, skipped: [] };
      }
      break;
    }
    default:
      response.error = { code: -32601, message: "Method not found" };
  }
  process.stdout.write(JSON.stringify(response) + "\n");
}
