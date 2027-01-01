import { z } from "zod";
import { handoverPartySchema } from "@/features/chats/handover/party";
import { waitingReplySchema } from "@/features/chats/handover/replies";
import type { HandoverState as WireState } from "@/lib/api/bindings/HandoverState";
import type { ValidatedWire } from "@/lib/api/validated-wire";

export const handoverOutstandingSchema = z.object({
  id: z.string(),
  kind: z.enum([
    "turn",
    "sub_agent",
    "background_task",
    "message",
    "service_change",
    "saving",
    "program",
  ]),
  title: z.string(),
  stoppable: z.boolean(),
  stopping: z.boolean(),
});

/** The open handoff of a Chat: who has it, and what it still waits for. */
export const handoverStateSchema = z.object({
  id: z.string(),
  phase: z.enum(["waiting", "review", "starting", "sending", "unknown"]),
  timing: z.enum(["now", "after_turn", "stop"]),
  from: handoverPartySchema,
  to: handoverPartySchema,
  /** A Turn of the outgoing side still runs. */
  running: z.boolean(),
  /** How its newest Turn ended; `lost` means no result was recorded. */
  ended: z.enum(["finished", "stopped", "failed", "limit", "lost"]).optional(),
  /** Raised by every save of the draft, also another window's. */
  draft_revision: z.number().int().nonnegative(),
  outstanding: z.array(handoverOutstandingSchema),
  /** Why the last try didn't start. */
  refusal: z.string().optional(),
  /** What the person wrote, while it is on its way or not confirmed. */
  instruction: z.string().optional(),
  /** The usage-limit restart the hold keeps. */
  restart_at: z.string().optional(),
  since: z.string(),
  sent_at: z.string().optional(),
  /** The person set it aside, and the destination's program has yet to end. */
  set_aside: z.boolean().optional(),
  /** Private replies that wait for the handoff to settle. */
  replies: z.array(waitingReplySchema).optional(),
});

export type HandoverOutstanding = z.infer<typeof handoverOutstandingSchema>;

export type HandoverState = ValidatedWire<
  typeof handoverStateSchema,
  Omit<WireState, "phase" | "timing" | "ended" | "outstanding"> &
    Pick<
      z.infer<typeof handoverStateSchema>,
      "phase" | "timing" | "ended" | "outstanding"
    >
>;
