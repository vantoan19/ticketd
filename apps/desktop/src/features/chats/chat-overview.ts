import { z } from "zod";
import { ticketAgentsSchema } from "./ticket-agents";

export const chatOverviewSchema = z.object({
  /** Waiting for the person, muted Chats included: the sidebar count. */
  needs_you: z.number().int().nonnegative(),
  /** An unseen outcome that does not wait for the person: the blue dot. */
  unread: z.number().int().nonnegative(),
  /** Waiting Chats that are not muted: the app-icon count. */
  app_icon: z.number().int().nonnegative(),
  working: z.number().int().nonnegative(),
  /** Agent rows keyed by ticket ID, from this device's Chat host. */
  ticket_agents: z.array(z.tuple([z.string(), ticketAgentsSchema])).nullish(),
});
export type ChatOverview = z.infer<typeof chatOverviewSchema>;
