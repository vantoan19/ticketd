import { createContext, useContext } from "react";
import {
  client,
  type FindFilter,
  type ProjectStatusColumn,
} from "@/lib/api/client";
import { read } from "@/lib/workspace-reads";

export const boardStatusLayoutRead = read({
  key: "board-status-layout",
  call: (filter: FindFilter) => client.boardStatusLayout(filter),
  failure: "load statuses for this view",
});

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
