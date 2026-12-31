import { expect, test } from "vitest";
import type { RecentConnectorCall } from "@/lib/api/plugins";
import { connectorActivity } from "./connector-activity";

let calls = 0;

function call(
  tool: string,
  target: string,
  more: Partial<Omit<RecentConnectorCall, "summary">> &
    Partial<RecentConnectorCall["summary"]> = {},
): RecentConnectorCall {
  const {
    connector = "linear",
    outcome = "made",
    link = null,
    why = null,
    ...rest
  } = more;
  calls += 1;
  return {
    id: `call-${calls}`,
    tool,
    kind: "read",
    started_at: "2026-12-31T12:00:00Z",
    chat_id: "chat-1",
    chat_title: "Checkout review",
    archived: false,
    harness: "codex",
    ...rest,
    summary: { connector, target, outcome, link, why },
  };
}

const titles = (...recent: RecentConnectorCall[]) =>
  connectorActivity(recent).map(({ title }) => title);

test.each([
  ["get_issue", "read", "MOR-128", "Read MOR-128", "Read MOR-128"],
  [
    "search_issues",
    "read",
    "“A2 paper”",
    "Searched issues for “A2 paper”",
    "Search issues for “A2 paper”",
  ],
  [
    "notion-search",
    "read",
    "“returns”",
    "Searched for “returns”",
    "Search for “returns”",
  ],
  ["list_teams", "read", "teams", "Listed teams", "List teams"],
  [
    "create_issue",
    "change",
    "“Print sizes”",
    "Created “Print sizes”",
    "Create “Print sizes”",
  ],
  [
    "update_issue",
    "change",
    "MOR-121 to Done",
    "Changed MOR-121 to Done",
    "Change MOR-121 to Done",
  ],
  [
    "create_comment",
    "send",
    "MOR-128",
    "Commented on MOR-128",
    "Comment on MOR-128",
  ],
] as const)(
  "%s says what happened, and only what was asked when it was declined",
  (tool, kind, target, made, declined) => {
    expect(titles(call(tool, target, { kind }))).toEqual([made]);
    expect(titles(call(tool, target, { kind, outcome: "declined" }))).toEqual([
      declined,
    ]);
  },
);

test("an item read with its comments is one row, dated by the newest call", () => {
  const issue = call("get_issue", "MOR-128");
  const comments = call("list_comments", "comments on MOR-128");

  expect(connectorActivity([comments, issue])).toEqual([
    { call: comments, title: "Read MOR-128 and its comments" },
  ]);
});

test("a search counts the results it then opened", () => {
  const search = call("notion-search", "“returns”", { connector: "notion" });
  const page = () => call("notion-fetch", "“Returns”", { connector: "notion" });

  expect(titles(page(), search)).toEqual([
    "Searched for “returns”, read 1 page",
  ]);
  expect(titles(page(), page(), search)).toEqual([
    "Searched for “returns”, read 2 pages",
  ]);
});

test("another Chat, a change or a failed read starts a row of its own", () => {
  const search = call("search_issues", "“A2 paper”");

  expect(
    titles(call("get_issue", "MOR-1", { chat_id: "chat-2" }), search),
  ).toHaveLength(2);
  expect(
    titles(call("update_issue", "MOR-1", { kind: "change" }), search),
  ).toHaveLength(2);
  expect(
    titles(call("get_issue", "MOR-1", { outcome: "not_made" }), search),
  ).toHaveLength(2);
});

test("a plugin's call shows the name of its tool and never joins another row", () => {
  const plugin = { connector: "plugin:print-shop:print-queue" };

  expect(
    titles(
      call("list_jobs", "list jobs", plugin),
      call("search_jobs", "search jobs", plugin),
    ),
  ).toEqual(["List jobs", "Search jobs"]);
});
