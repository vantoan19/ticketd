import { createContext, useContext } from "react";
import { client, type ProjectStatusColumn } from "@/lib/api/client";
import { read } from "@/lib/workspace-reads";

export const workspaceStatusColumnsRead = read({
  key: "workspace-status-columns",
  call: () => client.workspaceStatusColumns(),
  failure: "load Workspace statuses",
});

export const builtInStatuses: ProjectStatusColumn[] = [];
export const WorkspaceStatusColumns = createContext(builtInStatuses);

export function useWorkspaceStatusColumns() {
  return useContext(WorkspaceStatusColumns);
}
