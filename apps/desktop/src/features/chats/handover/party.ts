import { z } from "zod";
import type { HandoverParty as WireParty } from "@/lib/api/bindings/HandoverParty";
import type { ValidatedWire } from "@/lib/api/validated-wire";

export const nameSchema = z.object({ id: z.string(), name: z.string() });

/** One side of a handoff. An absent part is one the side does not say. */
export const handoverPartySchema = z.object({
  /** Absent for the Chat's ordinary Agent. */
  agent: nameSchema.optional(),
  harness: nameSchema,
  model: z.string().optional(),
  effort: z.string().optional(),
  permission: z.object({ id: z.string(), label: z.string() }).optional(),
  /** Display name of the signed-in account, when known. */
  account: z.string().optional(),
  /** The Agent is on another Harness than their profile names, here only. */
  for_this_chat_only: z.boolean().optional(),
});

export type HandoverParty = ValidatedWire<
  typeof handoverPartySchema,
  WireParty
>;

/** A change of recipient, program or login needs its own permission choice. */
export function handoverPartyKey(party: HandoverParty) {
  return JSON.stringify([party.agent?.id, party.harness.id, party.account]);
}
