import type { DesktopIconName } from "@/components/ui/desktop-icon";
import type { ConnectorToolSetting } from "@/lib/api/plugins";

export const connectorToolKindIcons = {
  read: "Eye",
  send: "Send",
  change: "Pencil",
  delete: "Trash",
} as const satisfies Record<ConnectorToolSetting["kind"], DesktopIconName>;

export function connectorToolName(tool: string) {
  const title = tool.replaceAll("_", " ");
  return title.charAt(0).toUpperCase() + title.slice(1);
}
