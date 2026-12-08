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
 * The Chat currently inspecting a ticket inside its inline Artifact Inspector,
 * so the ticket detail suppresses redundant self-Chat "Open Chat" actions.
 */
export const InspectingChatId = createContext<string | null>(null);
