import { createContext } from "react";
import type { ProjectStatus } from "@/lib/api/project-statuses";

export type WorkflowTab = "statuses" | "fields";
export type StatusReference = Pick<ProjectStatus, "id" | "name" | "kind">;
export type StatusFlowIntent =
  | { action: "open" | "rename" | "delete" | "insert"; step: StatusReference }
  | {
      action: "move";
      step: StatusReference;
      beside: StatusReference;
      after: boolean;
    };
export type WorkflowDestination = {
  id: string;
  step?: string;
  projectId?: string | null;
};
export type NavigateWorkflow = (
  scope:
    | string
    | {
        tab?: WorkflowTab;
        field?: string;
        statusEdit?: StatusFlowIntent;
        destination?: WorkflowDestination;
      },
  step?: string,
) => void;

/**
 * Opens Workspace Workflow settings or a Project's workflow. A Board column
 * can also name the status to show open.
 */
export const WorkflowNavigation = createContext<NavigateWorkflow | null>(null);
