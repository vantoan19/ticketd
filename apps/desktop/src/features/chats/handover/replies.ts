import { z } from "zod";
import type { WaitingReplyView } from "@/lib/api/bindings/WaitingReplyView";
import type { ValidatedWire } from "@/lib/api/validated-wire";

/** A private reply nobody was given yet. Its text is read on request only. */
export const waitingReplySchema = z.object({
  advice_id: z.string(),
  adviser_name: z.string(),
  /** The Agent that asked. */
  asked_by: z.string(),
  standing: z.discriminatedUnion("kind", [
    z.object({ kind: z.literal("held") }),
    z.object({
      kind: z.literal("next_message"),
      agent_id: z.string(),
      agent_name: z.string(),
    }),
    z.object({ kind: z.literal("withheld"), reason: z.string() }),
  ]),
});

export type WaitingReply = ValidatedWire<
  typeof waitingReplySchema,
  WaitingReplyView
>;
