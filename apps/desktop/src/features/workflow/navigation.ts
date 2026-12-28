import { createContext } from "react";

/** Opens a Project's workflow page, from its menu or the Display menu. */
export const WorkflowNavigation = createContext<
  ((projectId: string) => void) | null
>(null);
