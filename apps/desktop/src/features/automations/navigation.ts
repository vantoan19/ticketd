import { createContext } from "react";

/** Opens a run in the Automations page, from a ticket or the Inbox. */
export const RunNavigation = createContext<((runId: string) => void) | null>(
  null,
);

/** Opens one Automation in the Automations page, from a status it starts at. */
export const AutomationNavigation = createContext<
  ((automationId: string) => void) | null
>(null);
