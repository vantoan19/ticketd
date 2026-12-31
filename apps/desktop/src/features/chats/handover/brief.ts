import { z } from "zod";
import type { BriefEdit } from "@/lib/api/bindings/BriefEdit";
import type { HandoverBrief as Wire } from "@/lib/api/bindings/HandoverBrief";
import type { ValidatedWire } from "@/lib/api/validated-wire";

const section = z.object({
  id: z.string(),
  kind: z.enum([
    "request",
    "previous_request",
    "last_message",
    "answer",
    "message",
    "reply",
    "result",
    "effect",
    "attachment",
    "whiteboard",
  ]),
  title: z.string(),
  body: z.string(),
  original: z.string().nullable(),
  author: z.string().nullable(),
  at: z.string(),
  source: z
    .union([z.object({ message: z.string() }), z.object({ turn: z.string() })])
    .nullable(),
  caution: z.boolean(),
  attachments: z.array(z.string()),
  changed: z.boolean(),
  version: z.string(),
});

export const handoverBriefSchema = z.object({
  handover_id: z.string(),
  sections: z.array(section),
  left_out: z.array(
    z.object({
      section,
      why: z.enum([
        "no_room",
        "guest",
        "removed",
        "not_copied",
        "earlier",
        "gone",
      ]),
    }),
  ),
  more_left_out: z.boolean(),
  room: z.object({ limit: z.number(), used: z.number(), over: z.number() }),
  version: z.string(),
});

/** What the next Agent is told of a Chat, as the person can still change it. */
export type HandoverBrief = ValidatedWire<typeof handoverBriefSchema, Wire>;

export type { BriefEdit };
