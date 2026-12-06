import { createContext } from "react";

export const TicketNavigation = createContext<
  ((reference: string) => void) | null
>(null);

/**
 * The ticket open beside the Chat in view, by reference. Its chip shows as
 * selected, and the Chat's own Expand and Close step aside while it is open.
 */
export const BesideTicket = createContext<string | null>(null);

/**
 * Opens a ticket in All tickets, from where a surface overrides TicketNavigation
 * to open it beside something (a Chat). Absent where there is no such override.
 */
export const AllTicketsNavigation = createContext<
  ((reference: string) => void) | null
>(null);
