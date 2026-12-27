import { createContext } from "react";
import type { RecordClickOptions } from "@/features/tabs/record-tab-navigation";

/** `backLabel` names where the reader's Back goes when the caller knows (a Plan). */
export const DocumentNavigation = createContext<
  ((id: string, backLabel?: string) => void) | null
>(null);

export const PlanNavigation = createContext<
  ((id: string, options?: RecordClickOptions) => void) | null
>(null);

/** Opens a board, or a note on its board (several of one board's together). */
export const WhiteboardNavigation = createContext<
  ((link: { board: string } | { note: string | string[] }) => void) | null
>(null);

/** Follows a `ticketd://artifact/` link. */
export const ArtifactNavigation = createContext<((uri: string) => void) | null>(
  null,
);

/** Opens an Artifact, by its id, at its current version. */
export const ArtifactOpener = createContext<((id: string) => void) | null>(
  null,
);

/** Opens a Project's tickets, by its id. */
export const ProjectNavigation = createContext<((id: string) => void) | null>(
  null,
);

/**
 * Opens the graph around an item (a ticket reference, Document or Plan id);
 * `dependencies` opens a ticket's graph on its dependencies.
 */
export const ContextGraphNavigation = createContext<
  | ((
      id: string,
      options?: { dependencies?: boolean; workspacePlan?: string },
    ) => void)
  | null
>(null);

/** Commands from the palette target the mounted, active Workspace graph. */
export const WORKSPACE_GRAPH_COMMAND = "ticketd:workspace-graph-command";
export function workspaceGraphCommand(command: "filter" | "view") {
  window.dispatchEvent(
    new CustomEvent(WORKSPACE_GRAPH_COMMAND, { detail: command }),
  );
}
