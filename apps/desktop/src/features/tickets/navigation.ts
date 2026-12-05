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
 * Opens a ticket in a new pane beside the one being read, where the surface
 * has room for one (the ticket detail: it takes the list's place and Back
 * closes it). Null where there is no place beside, so chips offer no Open beside.
 */
export const OpenTicketBeside = createContext<
  ((reference: string) => void) | null
>(null);
