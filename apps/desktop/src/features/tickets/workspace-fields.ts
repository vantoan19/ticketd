import { createContext, useContext } from "react";
import type { ProjectField } from "@/lib/api/client";
import { projectFieldsClient } from "@/lib/api/project-fields";
import { read } from "@/lib/workspace-reads";

const EMPTY: ProjectField[] = [];

export const workspaceFieldColumnsRead = read({
  key: "workspace-field-columns",
  call: () => projectFieldsClient.workspaceColumns(),
  failure: "load Workspace fields",
});

export const WorkspaceFieldColumns = createContext<ProjectField[] | undefined>(
  EMPTY,
);

export function useWorkspaceFieldColumns() {
  return useContext(WorkspaceFieldColumns) ?? EMPTY;
}
