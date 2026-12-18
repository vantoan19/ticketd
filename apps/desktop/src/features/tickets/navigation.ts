import { createContext } from "react";
import type { RecordClickOptions } from "@/features/tabs/record-tab-navigation";

export const TicketNavigation = createContext<
  ((reference: string, options?: RecordClickOptions) => void) | null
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

/**
 * Opens a ticket in a new pane beside the one being read, where the surface
 * has room for one (the ticket detail: it takes the list's place and Back
 * closes it). Null where there is no place beside, so chips offer no Open beside.
 */
export const OpenTicketBeside = createContext<
  ((reference: string) => void) | null
>(null);

/**
 * The Chat currently inspecting a ticket inside its inline Artifact Inspector,
 * so the ticket detail suppresses redundant self-Chat "Open Chat" actions.
 */
export const InspectingChatId = createContext<string | null>(null);
