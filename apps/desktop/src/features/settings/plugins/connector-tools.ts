import type { DesktopIconName } from "@/components/ui/desktop-icon";
import type { ConnectorToolSetting } from "@/lib/api/plugins";

type Kind = ConnectorToolSetting["kind"];

export const connectorToolKindIcons = {
  read: "Eye",
  send: "Pencil",
  change: "Pencil",
  delete: "Trash",
} as const satisfies Record<Kind, DesktopIconName>;

/** People choose for sending and changing together. Deleting stays on its own. */
export const connectorToolGroups = [
  { id: "read", title: "Read", kinds: ["read"] },
  { id: "change", title: "Send and change", kinds: ["send", "change"] },
  { id: "delete", title: "Delete", kinds: ["delete"] },
] as const satisfies { id: Kind; title: string; kinds: readonly Kind[] }[];

export function connectorToolName(tool: string) {
  const title = tool.replaceAll("_", " ");
  return title.charAt(0).toUpperCase() + title.slice(1);
}

/** ticketd words its own connectors' tools. A plugin's tool only has its name. */
export function connectorToolTitle(
  tool: Pick<ConnectorToolSetting, "connector" | "tool" | "description">,
) {
  return tool.connector.startsWith("plugin:")
    ? connectorToolName(tool.tool)
    : tool.description.trim() || connectorToolName(tool.tool);
}

// What a closed group says for tools that need several words to tell apart.
const summaryTitles: Record<string, string> = {
  "List issues": "Search issues",
  "List projects": "List projects and teams",
  "Read a project": "List projects and teams",
  "List teams": "List projects and teams",
  "Read a team": "List projects and teams",
  "Read issue comments": "Read comments",
  "Read page comments": "Read comments",
  "Change an issue’s status": "Change an issue",
  "Add an issue comment": "Add a comment",
  "Add a page comment": "Add a comment",
};

/** "Search, read a page, read comments", or a count when that gets too long. */
export function summarizeTools(tools: ConnectorToolSetting[]) {
  const titles = tools.map((tool) => {
    const title = connectorToolTitle(tool);
    return summaryTitles[title] ?? title;
  });
  const summary = titles
    .filter((title, index) => titles.lastIndexOf(title) === index)
    .map((title, index) =>
      index ? title.charAt(0).toLowerCase() + title.slice(1) : title,
    )
    .join(", ");
  return summary.length <= 90 ? summary : countTools(tools.length);
}

export function countTools(count: number) {
  return count === 1 ? "1 tool" : `${count} tools`;
}
