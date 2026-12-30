import { g } from "@/lib/wire-guard";
import type { ChatOverview as WireChatOverview } from "@/lib/api/bindings/ChatOverview";
import type { ValidatedWire } from "@/lib/api/validated-wire";
import { ticketAgentsSchema } from "./ticket-agents";

export const chatOverviewSchema = g.object({
  /** Waiting for the person, muted Chats included: the sidebar count. */
  needs_you: g.number().int().nonnegative(),
  /** An unseen outcome that does not wait for the person: the blue dot. */
  unread: g.number().int().nonnegative(),
  /** Waiting Chats that are not muted: the app-icon count. */
  app_icon: g.number().int().nonnegative(),
  working: g.number().int().nonnegative(),
  /** Agent rows keyed by ticket ID, from this device's Chat host. */
  ticket_agents: g.array(g.tuple([g.string(), ticketAgentsSchema])).nullish(),
});
export type ChatOverview = ValidatedWire<
  typeof chatOverviewSchema,
  // The ticket agents schema accepts the active subset of the Rust work lifecycle.
  Omit<WireChatOverview<unknown>, "ticket_agents">
>;
