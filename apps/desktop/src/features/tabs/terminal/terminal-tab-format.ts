import { homeRelative, withoutVerbatim } from "@/lib/paths";

/** Formats a folder path for terminal footer and tooltip display. */
export function formatTerminalFolder(folder?: string | null): string {
  if (!folder) return "";
  return homeRelative(withoutVerbatim(folder));
}

/**
 * Formats the Design v4 terminal tab tooltip:
 * `[title, hidden ? "Hidden from agents" : "", failed ? "Failed" : running ? "Running" : "", folder].filter(Boolean).join(" · ")`.
 */
export function terminalTabTooltip(state: {
  title: string;
  folder?: string | undefined;
  hiddenFromAgents?: boolean | undefined;
  running?: boolean | undefined;
  failed?: boolean | undefined;
}): string {
  const folder = formatTerminalFolder(state.folder);
  return [
    state.title,
    state.hiddenFromAgents ? "Hidden from agents" : "",
    state.failed ? "Failed" : state.running ? "Running" : "",
    folder,
  ]
    .filter(Boolean)
    .join(" · ");
}
