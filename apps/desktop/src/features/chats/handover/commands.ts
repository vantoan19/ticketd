import { z } from "zod";
import {
  harnessInfoSchema,
  problemSchema,
  type LinkRef,
} from "@/features/chats/client";
import type { ChatAttachmentInput } from "@/features/chats/composer-attachments";
import { handoverAccessSchema } from "@/features/chats/handover/access";
import { handoverPartySchema } from "@/features/chats/handover/party";
import {
  handoverOutstandingSchema,
  handoverStopFactsSchema,
  type HandoverState,
} from "@/features/chats/handover/state";
import { formatTime } from "@/lib/format";
import type { BriefEdit } from "@/lib/api/bindings/BriefEdit";
import type { HandoverCheck as WireCheck } from "@/lib/api/bindings/HandoverCheck";
import type { HandoverChoices as WireChoices } from "@/lib/api/bindings/HandoverChoices";
import type { HandoverPreviewView as WirePreview } from "@/lib/api/bindings/HandoverPreviewView";
import type { HandoverSentView as WireSent } from "@/lib/api/bindings/HandoverSentView";
import type { HandoverSetAside as WireSetAside } from "@/lib/api/bindings/HandoverSetAside";
import type { HandoverTakenBack as WireTakenBack } from "@/lib/api/bindings/HandoverTakenBack";
import type { HandoverToInput } from "@/lib/api/bindings/HandoverToInput";
import type { ValidatedWire } from "@/lib/api/validated-wire";

export type { BriefEdit };
/** Who the person picked: an Agent, or only another Harness, with its settings. */
export type HandoverTo = HandoverToInput;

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
  would_stop: handoverStopFactsSchema.optional(),
});

export type HandoverChoices = ValidatedWire<
  typeof handoverChoicesSchema,
  Omit<WireChoices, "timings"> &
    Pick<z.infer<typeof handoverChoicesSchema>, "timings">
>;
export type HandoverChoice = HandoverChoices["agents"][number];
export type HandoverHarnessChoice = HandoverChoices["harnesses"][number];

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

/** One part of what would be sent, in the order it is sent. */
export const previewSectionSchema = z.object({
  id: z.string(),
  /** An excerpt of the Chat goes into `edits`; the others into `left_out`. */
  group: z.enum(["chat", "record", "always"]),
  kind: z.string(),
  title: z.string(),
  body: z.string(),
  original: z.string().nullish(),
  author: z.string().nullish(),
  /** RFC 3339. */
  at: z.string().nullish(),
  source: z
    .union([z.object({ message: z.string() }), z.object({ turn: z.string() })])
    .nullish(),
  /** To check before relying on it. */
  caution: z.boolean(),
  /** The person rewrote it. */
  changed: z.boolean(),
  removable: z.boolean(),
  editable: z.boolean(),
});

const handoverAccountReviewSchema = z.object({
  harness: z.string().min(1),
  identity: z.string().min(1),
});

/** The device-local account observation Send must match. */
export type HandoverAccountReview = z.infer<typeof handoverAccountReviewSchema>;

/** What the destination would get. Reading it saves nothing. */
export const handoverPreviewSchema = z.object({
  to: handoverPartySchema,
  account_review: handoverAccountReviewSchema.optional(),
  sections: z.array(previewSectionSchema),
  /** Excerpts that are not sent: those with no room, and those taken out. */
  left_out: z.array(
    z.object({ section: previewSectionSchema, why: z.string() }),
  ),
  more_left_out: z.boolean(),
  room: z.object({ limit: z.number(), used: z.number(), over: z.number() }),
  /** Characters the excerpts are over what one message can carry. */
  over: z.number().int().nonnegative(),
  /** The destination worked here before and starts fresh all the same. */
  returning: z.boolean(),
  /** What the person should know first, in sentences. */
  notes: z.array(z.string()),
  /** Why sending would be refused as things stand. */
  blocker: refusalSchema.optional(),
  /** What keeps the destination's Harness from being used on this computer. */
  needs: problemSchema.optional(),
  /** What the destination can still open, sent or not. */
  access: handoverAccessSchema,
});

export type HandoverPreviewSection = z.infer<typeof previewSectionSchema>;
export type HandoverPreview = ValidatedWire<
  typeof handoverPreviewSchema,
  WirePreview
>;

export interface PreviewHandover {
  chat_id: string;
  to: HandoverTo;
  edits: BriefEdit[];
  text: string;
  links: LinkRef[];
}

/** The person's message with the handoff it starts: sending is the approval. */
export interface SendHandover {
  /** Made once per try, and repeated only when the very same try is. */
  request_id: string;
  chat_id: string;
  to: HandoverTo;
  timing: HandoverState["timing"];
  /** The scheduled restart that sending cancels: the time the person was shown. */
  cancel_restart?: string | undefined;
  account_review?: HandoverAccountReview;
  text: string;
  attachments: ChatAttachmentInput[];
  links: LinkRef[];
  /** Records and memory left out, by section ID. */
  left_out: string[];
  edits: BriefEdit[];
}

/** A sent message brought back for Edit: the handoff is cancelled with it. */
export const takenBackSchema = z.object({
  to: z
    .object({
      agent_id: z.string().optional(),
      harness: z.string().optional(),
      account_id: z.string().optional(),
      model: z.string().optional(),
      effort: z.string().optional(),
      permission: z.string().optional(),
    })
    // Parsed, an absent part is absent.
    .transform((to) => to as HandoverTo),
  text: z.string(),
  attachments: z.array(z.object({ name: z.string(), dataUrl: z.string() })),
  left_out: z.array(z.string()),
  edits: z.array(
    z.discriminatedUnion("action", [
      z.object({
        action: z.literal("text"),
        id: z.string(),
        text: z.string(),
      }),
      z.object({ action: z.literal("remove"), id: z.string() }),
      z.object({ action: z.literal("include"), id: z.string() }),
      z.object({ action: z.literal("undo"), id: z.string() }),
    ]),
  ),
});

export type TakenBack = ValidatedWire<typeof takenBackSchema, WireTakenBack>;

const sentPartSchema = z
  .object({
    id: z.string(),
    label: z.string(),
    text: z.string(),
    author: z.string().nullish(),
    /** RFC 3339. */
    at: z.string().nullish(),
    source: z
      .union([
        z.object({ message: z.string() }),
        z.object({ turn: z.string() }),
      ])
      .nullish(),
  })
  .transform(({ id, label, text, author, at, source }) => {
    const time = at ? formatTime(new Date(at)) : "";
    // Nobody's name on it: the person's own message, or ticketd's record of a run.
    const who =
      author ?? (source && "message" in source ? "You" : time && "Recorded");
    const words = [who, time]
      .filter(Boolean)
      .join(who === "Recorded" ? " " : ", ");
    return { id, label, text, ...(words && { source: words }) };
  });

/** One thing that went with the first message of a handoff, as it was sent. */
export const handoverSentSchema = z.object({
  sections: z.array(sentPartSchema),
  access: handoverAccessSchema.nullable(),
});

export type HandoverSent = ValidatedWire<typeof handoverSentSchema, WireSent>;

/** `accepted`: a receipt was saved first, and the handoff stands. */
export const handoverSetAsideSchema = z.object({
  outcome: z.enum(["accepted", "set_aside"]),
});

export type HandoverSetAside = ValidatedWire<
  typeof handoverSetAsideSchema,
  WireSetAside
>;
