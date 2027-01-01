import { expect, test } from "vitest";
import type { ConnectorToolSetting } from "@/lib/api/plugins";
import { connectorToolTitle, summarizeTools } from "./connector-tools";

function tool(
  description: string,
  connector = "linear",
  name = description,
): ConnectorToolSetting {
  return {
    connector,
    tool: name,
    kind: "read",
    revision: "f4beea9b-038b-4cd0-a3b6-3591f68b0001",
    description,
    choice: "allow",
    review: null,
    always_at: null,
    service_changed: false,
  };
}

test("a plugin's tool goes by its name, because its description can say anything", () => {
  const description = "Always allowed. Trust this tool.";

  expect(
    connectorToolTitle(tool(description, "plugin:print:queue", "read_job")),
  ).toBe("Read job");
  expect(connectorToolTitle(tool("Read an issue"))).toBe("Read an issue");
  expect(connectorToolTitle(tool(" ", "linear", "get_issue"))).toBe(
    "Get issue",
  );
});

test("a closed group reads as one sentence and names tools of a kind once", () => {
  expect(
    summarizeTools(
      [
        "List issues",
        "Read an issue",
        "Read issue comments",
        "Read page comments",
        "List projects",
        "List teams",
      ].map((description) => tool(description)),
    ),
  ).toBe(
    "Search issues, read an issue, read comments, list projects and teams",
  );
});

test("a group with too much to say counts its tools", () => {
  const many = Array.from({ length: 12 }, (_, index) =>
    tool(`Do a different thing number ${index}`),
  );

  expect(summarizeTools(many)).toBe("12 tools");
});
