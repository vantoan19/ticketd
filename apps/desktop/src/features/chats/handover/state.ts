import { z } from "zod";
import { chatAttachmentSchema } from "@/features/chats/chat-attachment";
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

/** What stopping now would end. Edits and outside changes already made remain. */
export const handoverStopFactsSchema = z.object({
  turn: z.boolean(),
  sub_agents: z.number().int().nonnegative(),
  background_tasks: z.number().int().nonnegative(),
  /** Questions to other Agents that are not answered yet. */
  advice: z.number().int().nonnegative(),
  /** Sub-agents and tasks that only stopping everything ends. */
  stay_running: z.number().int().nonnegative(),
});

/** Why a sent message waits for the person instead of going by itself. */
export const handoverWaitSchema = z.enum([
  "stopped",
  "failed",
  "limit",
  "reopened",
  "sign_in",
  "folder",
  "changed",
  "account_review",
  "gone",
  "refused",
]);

/** The open handoff of a Chat: the sent message, and what it still waits for. */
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
  outstanding: z.array(handoverOutstandingSchema),
  /** `sentence` is the host's own, given for `changed`, `gone`, `refused` and sign-in. */
  waits: z
    .object({
      why: handoverWaitSchema,
      revision: z.string().optional(),
      sentence: z.string().optional(),
    })
    .optional(),
  /** The person's words and files, from the moment they were sent. */
  message: z.string(),
  files: z.array(chatAttachmentSchema),
  /** Queued messages written after it, which go to the next one behind it. */
  behind: z.array(z.string()),
  would_stop: handoverStopFactsSchema.optional(),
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
export type HandoverWait = z.infer<typeof handoverWaitSchema>;
export type HandoverState = ValidatedWire<
  typeof handoverStateSchema,
  // The host words an outstanding thing's kind as plain text.
  Omit<WireState, "outstanding"> &
    Pick<z.infer<typeof handoverStateSchema>, "outstanding">
>;
