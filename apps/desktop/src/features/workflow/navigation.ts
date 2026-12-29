import { createContext } from "react";

export type WorkflowTab = "statuses" | "fields";
export type NavigateWorkflow = (
  scope: string | { tab?: WorkflowTab; field?: string },
  step?: string,
) => void;

/**
 * Opens Workspace Workflow settings or a Project's workflow. A Board column
 * can also name the status to show open.
 */
export const WorkflowNavigation = createContext<NavigateWorkflow | null>(null);
