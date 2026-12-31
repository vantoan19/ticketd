import { z } from "zod";
import { chatAttachmentSchema } from "@/features/chats/chat-attachment";
import { handoverPartySchema } from "@/features/chats/handover/party";
import type { HeldMessage as WireHeld } from "@/lib/api/bindings/HeldMessage";
import type { SendHeldInput } from "@/lib/api/bindings/SendHeldInput";
import type { ValidatedWire } from "@/lib/api/validated-wire";

/** A message a handoff left waiting. It never goes out by itself. */
export const heldMessageSchema = z.object({
  id: z.string(),
  text: z.string(),
  attachments: z.array(chatAttachmentSchema).optional(),
  editing: z.boolean(),
  /** Whom it was written for, under the names used then. */
  to: handoverPartySchema,
  kind: z.enum(["message", "review", "reply"]),
  /** Why it cannot be sent as it is. */
  cannot_send: z.string().optional(),
});

export type HeldMessage = ValidatedWire<
  typeof heldMessageSchema,
  Omit<WireHeld, "kind"> & Pick<z.infer<typeof heldMessageSchema>, "kind">
>;

export type SendHeld = SendHeldInput;
