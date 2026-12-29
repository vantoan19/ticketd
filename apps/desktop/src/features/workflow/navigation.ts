import { createContext } from "react";

/**
 * Opens a Project's workflow page, from its menu, the Display menu or an Agent's
 * face on a Board column, which names the status to show open.
 */
export const WorkflowNavigation = createContext<
  ((projectId: string, step?: string) => void) | null
>(null);
