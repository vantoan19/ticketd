import type { RecentConnectorCall } from "@/lib/api/plugins";
import { connectorToolName } from "./connector-tools";

export type ConnectorActivityRow = {
  /** The newest call the row tells about. */
  call: RecentConnectorCall;
  title: string;
};

/** What a call does, from its name: every connector names its tools alike. */
function callKind({ kind, tool }: RecentConnectorCall) {
  if (/comment/i.test(tool)) return "comment";
  if (/search/i.test(tool)) return "search";
  if (/^list/i.test(tool)) return "list";
  if (kind === "read") return "read";
  return /create/i.test(tool) ? "create" : kind;
}

function sentence(call: RecentConnectorCall) {
  // A plugin's tool can do anything, so its name is all we can tell.
  if (call.summary.connector.startsWith("plugin:"))
    return connectorToolName(call.tool);
  const { target, outcome } = call.summary;
  const made = outcome === "made";
  const reads = call.kind === "read";
  switch (callKind(call)) {
    case "comment":
      if (reads) return `Read ${target}`;
      return `${made ? "Commented" : "Comment"} on ${target}`;
    case "search":
      return `${made ? "Searched" : "Search"} ${
        target.startsWith("“")
          ? `${/issue/i.test(call.tool) ? "issues " : ""}for ${target}`
          : target
      }`;
    case "list":
      return `${made ? "Listed" : "List"} ${target}`;
    case "read":
      return `Read ${target}`;
    case "create":
      return `${made ? "Created" : "Create"} ${target}`;
    case "delete":
      return `${made ? "Deleted" : "Delete"} ${target}`;
    default:
      return `${made ? "Changed" : "Change"} ${target}`;
  }
}

/**
 * Newest first, one row for each thing an agent did. Reading an item with its
 * comments is one thing, and so is a search with the results it then opened.
 */
export function connectorActivity(
  calls: RecentConnectorCall[],
): ConnectorActivityRow[] {
  const rows: (ConnectorActivityRow & {
    first: RecentConnectorCall;
    opened: number;
  })[] = [];
  for (const call of [...calls].reverse()) {
    const last = rows.at(-1);
    if (last && follows(last.first, call)) {
      const kind = callKind(call);
      const before = callKind(last.first);
      if (
        kind === "comment" &&
        before === "read" &&
        call.summary.target === `comments on ${last.first.summary.target}`
      ) {
        last.call = call;
        last.title = `${sentence(last.first)} and its comments`;
        continue;
      }
      if (kind === "read" && before === "search") {
        const noun = /issue/i.test(call.tool) ? "issue" : "page";
        last.opened += 1;
        last.call = call;
        last.title = `${sentence(last.first)}, read ${last.opened} ${noun}${last.opened === 1 ? "" : "s"}`;
        continue;
      }
    }
    rows.push({ call, title: sentence(call), first: call, opened: 0 });
  }
  return rows.reverse().map(({ call, title }) => ({ call, title }));
}

function follows(first: RecentConnectorCall, call: RecentConnectorCall) {
  return (
    first.chat_id === call.chat_id &&
    [first, call].every(
      ({ kind, summary }) =>
        kind === "read" &&
        summary.outcome === "made" &&
        !summary.connector.startsWith("plugin:"),
    )
  );
}
