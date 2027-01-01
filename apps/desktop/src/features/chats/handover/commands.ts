import { z } from "zod";
import { chatAttachmentSchema } from "@/features/chats/chat-attachment";
import { harnessInfoSchema, problemSchema } from "@/features/chats/client";
import { handoverPartySchema } from "@/features/chats/handover/party";
import {
  handoverOutstandingSchema,
  type HandoverState,
} from "@/features/chats/handover/state";
import type { BeginHandoverInput } from "@/lib/api/bindings/BeginHandoverInput";
import type { ChangeHandoverInput } from "@/lib/api/bindings/ChangeHandoverInput";
import type { ContinueHandoverInput } from "@/lib/api/bindings/ContinueHandoverInput";
import type { HandoverCheck as WireCheck } from "@/lib/api/bindings/HandoverCheck";
import type { HandoverChoices as WireChoices } from "@/lib/api/bindings/HandoverChoices";
import type { HandoverContinued as WireContinued } from "@/lib/api/bindings/HandoverContinued";
import type { HandoverDraftView as WireDraft } from "@/lib/api/bindings/HandoverDraftView";
import type { HandoverReviewView as WireReview } from "@/lib/api/bindings/HandoverReviewView";
import type { HandoverSetAside as WireSetAside } from "@/lib/api/bindings/HandoverSetAside";
import type { ValidatedWire } from "@/lib/api/validated-wire";

const refusalSchema = z.object({ code: z.string(), sentence: z.string() });

/** A Harness the Chat can switch to, from what is already known of it. */
const handoverHarnessSchema = z.object({
  to: handoverPartySchema,
  /** Why it cannot be chosen now. */
  blocker: refusalSchema.optional(),
  /** What keeps it from being used on this computer, as New Chat words it. */
  needs: problemSchema.optional(),
  /** What to know before choosing it, in sentences. */
  notes: z.array(z.string()),
  /** Everything but the one `to` names must be chosen on purpose. */
  permissions: harnessInfoSchema.shape.permissions,
  /** Absent when there is room left. */
  usage: z
    .discriminatedUnion("state", [
      z.object({
        state: z.literal("limit_reached"),
        /** Seconds since the Unix epoch. */
        resets_at: z.number().int().nonnegative().optional(),
      }),
      z.object({ state: z.literal("unknown") }),
    ])
    .optional(),
});

export const handoverChoicesSchema = z.object({
  from: handoverPartySchema,
  agents: z.array(
    z.object({
      to: handoverPartySchema,
      /** Why this one cannot be chosen now. */
      blocker: refusalSchema.optional(),
      /** What keeps their Harness from being used, when it is not the Chat's. */
      needs: problemSchema.optional(),
      /** What to know before choosing this one, in sentences. */
      notes: z.array(z.string()),
    }),
  ),
  /** The other Harnesses, with whoever is responsible. */
  harnesses: z.array(handoverHarnessSchema),
  /** Messages waiting in the Queue. */
  queued: z.number().int().nonnegative(),
  /** A Turn, a sub-agent or a background task still works in the Chat. */
  running: z.boolean(),
  /** When the handoff can take place, the default first. */
  timings: z.array(z.enum(["now", "after_turn", "stop"])),
  restart_at: z.string().optional(),
  /** What stopping now would end. Edits and outside changes already made remain. */
  would_stop: z
    .object({
      turn: z.boolean(),
      sub_agents: z.number().int().nonnegative(),
      background_tasks: z.number().int().nonnegative(),
      /** Questions to other Agents that are not answered yet. */
      advice: z.number().int().nonnegative(),
      /** Sub-agents and tasks that only stopping everything ends. */
      stay_running: z.number().int().nonnegative(),
    })
    .optional(),
});

export type HandoverChoices = ValidatedWire<
  typeof handoverChoicesSchema,
  Omit<WireChoices, "timings"> &
    Pick<z.infer<typeof handoverChoicesSchema>, "timings">
>;

export type ChangeHandover = ChangeHandoverInput;

export type BeginHandover = Omit<BeginHandoverInput, "timing"> & {
  timing: HandoverState["timing"];
};

export const handoverCheckSchema = z.object({
  /** Empty once the outgoing side has ended. */
  outstanding: z.array(handoverOutstandingSchema),
  /** A Turn that ended without a recorded result. */
  lost_turn: z.string().optional(),
});

export type HandoverCheck = ValidatedWire<
  typeof handoverCheckSchema,
  Omit<WireCheck, "outstanding"> &
    Pick<z.infer<typeof handoverCheckSchema>, "outstanding">
>;

const partSchema = z.object({ id: z.string(), version: z.string() });

export const handoverReviewSchema = z.object({
  handover_id: z.string(),
  chat_id: z.string(),
  to: handoverPartySchema,
  destination: z.object({
    agent_id: z.string().nullable(),
    agent_name: z.string().nullable(),
    participant: z.string().nullable(),
    harness: z.string(),
    account_id: z.string().nullable(),
    model: z.string().nullable(),
    effort: z.string().nullable(),
    permission: z.string().nullable(),
  }),
  /** Why Continue would be refused as things stand. */
  blocker: refusalSchema.optional(),
  /** What to know first, as it stands now. */
  notes: z.array(z.string()),
  /** The destination had a session here before; it starts fresh all the same. */
  returning: z.boolean(),
  folder: z.string(),
  /** In the order they are sent. */
  sections: z.array(
    z.object({
      id: z.string(),
      version: z.string(),
      kind: z.enum(["agent_defaults", "memory", "task_context"]),
      title: z.string(),
      body: z.string(),
      removable: z.boolean(),
    }),
  ),
  /** Characters the excerpts are over what one handoff can carry. */
  over: z.number().int().nonnegative(),
  /** Everything that can change. Continue names the ones that were read. */
  parts: z.array(partSchema),
  version: z.string(),
  /** What the person has written so far. */
  draft: z.string(),
  draft_revision: z.number().int().nonnegative(),
});

export type HandoverReview = ValidatedWire<
  typeof handoverReviewSchema,
  WireReview
>;

export type ContinueHandover = ContinueHandoverInput;

/** What the person has written for the destination, as saved. */
export const handoverDraftSchema = z.object({
  text: z.string(),
  files: z.array(chatAttachmentSchema),
  revision: z.number().int().nonnegative(),
});

export type HandoverDraft = ValidatedWire<
  typeof handoverDraftSchema,
  WireDraft
>;

/** `accepted`: a receipt was saved first, and the handoff stands. */
export const handoverSetAsideSchema = z.object({
  outcome: z.enum(["accepted", "set_aside"]),
});

export type HandoverSetAside = ValidatedWire<
  typeof handoverSetAsideSchema,
  WireSetAside
>;

export const handoverContinuedSchema = z.discriminatedUnion("outcome", [
  z.object({ outcome: z.literal("sent") }),
  /** Nothing was sent: these parts differ from what the person read. */
  z.object({ outcome: z.literal("changed"), changed: z.array(z.string()) }),
]);

export type HandoverContinued = ValidatedWire<
  typeof handoverContinuedSchema,
  WireContinued
>;
