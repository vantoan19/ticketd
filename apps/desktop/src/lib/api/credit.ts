import { g, type Infer } from "@/lib/wire-guard";

/**
 * The sub-agent a ticket's Activity or status change is credited to, on this
 * computer. Chats do not sync, so the host sends it only where it knows the
 * Chat; elsewhere the field is absent and only the author shows.
 */
export const creditedSubAgentSchema = g.object({
  chat_id: g.string(),
  retention: g.enum(["active", "archived", "trashed"]).default("active"),
  /** The SubAgent.id in that Chat. */
  sub_agent: g.string(),
  title: g.string(),
});
export type CreditedSubAgent = Infer<typeof creditedSubAgentSchema>;
