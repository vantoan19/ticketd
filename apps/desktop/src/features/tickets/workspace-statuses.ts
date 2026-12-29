import { createContext, useContext } from "react";
import { client, type ProjectStatusColumn } from "@/lib/api/client";
import { read } from "@/lib/workspace-reads";

export const workspaceStatusColumnsRead = read({
  key: "workspace-status-columns",
  call: () => client.workspaceStatusColumns(),
  failure: "load Workspace statuses",
});

const builtInStatuses: ProjectStatusColumn[] = [];
// Undefined means the catalog has not loaded. An empty catalog confirms built-ins.
export const WorkspaceStatusColumns = createContext<
  ProjectStatusColumn[] | undefined
>(undefined);

export function useWorkspaceStatusColumns() {
  return useContext(WorkspaceStatusColumns) ?? builtInStatuses;
}
