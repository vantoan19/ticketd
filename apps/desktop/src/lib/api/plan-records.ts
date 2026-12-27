import { lazySchema } from "@/lib/api/lazy-schema";
import { z } from "zod";
import { attachmentSchema } from "./attachments";
import { evidencePageSchema, evidenceSchema } from "./client";
import { latestUpdateSchema } from "./progress";
import type { PlanEvent as WirePlanEvent } from "./bindings/PlanEvent";
import type { PlanFeedEntry as WirePlanFeedEntry } from "./bindings/PlanFeedEntry";
import type { PlanUpdate as WirePlanUpdate } from "./bindings/PlanUpdate";
import type { ValidatedWire } from "./validated-wire";

export const updateDetailsSchema = lazySchema(() =>
  z.object({
    heading: z.string(),
    trashed: z.boolean(),
    attached: z.boolean(),
  }),
);

export const planUpdateSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    plan_id: z.string(),
    brief: z.string(),
    reported_at: z.string(),
    updated_at: z.string(),
    editing_agent: z.string().nullable(),
    supporting_document_id: z.string().nullable(),
    details: updateDetailsSchema.nullable(),
  }),
);

export const planEventSchema = lazySchema(() => {
  const common = {
    id: z.string(),
    plan_id: z.string(),
    occurred_at: z.string(),
    editing_agent: z.string().nullable(),
  };
  return z.discriminatedUnion("kind", [
    z.object({
      ...common,
      kind: z.literal("plan_renamed"),
      from: z.string(),
      to: z.string(),
    }),
    z.object({ ...common, kind: z.literal("plan_purpose_changed") }),
    z.object({
      ...common,
      kind: z.literal("plan_spec_changed"),
      from: z.string().nullable(),
      to: z.string().nullable(),
      to_heading: z.string().nullable(),
    }),
    z.object({
      ...common,
      kind: z.literal("plan_archived_or_reactivated"),
      archived: z.boolean(),
    }),
    z.object({
      ...common,
      kind: z.literal("plan_evidence_changed"),
      evidence_kind: evidenceSchema.shape.kind,
      name: z.string(),
      added: z.boolean(),
    }),
  ]);
});

export const planFeedEntrySchema = lazySchema(() =>
  z.discriminatedUnion("type", [
    z.object({ type: z.literal("authored"), update: planUpdateSchema }),
    z.object({ type: z.literal("automatic"), event: planEventSchema }),
  ]),
);

export const planRecordSchema = lazySchema(() =>
  z.object({
    plan_id: z.string(),
    latest_update: latestUpdateSchema.nullable(),
    update_count: z.number().int().nonnegative(),
    event_count: z.number().int().nonnegative(),
    seen_through: z.string().nullable(),
    unread: z.boolean(),
    evidence: evidencePageSchema,
    files: z.array(attachmentSchema),
  }),
);

export type PlanUpdate = ValidatedWire<typeof planUpdateSchema, WirePlanUpdate>;
export type PlanEvent = ValidatedWire<typeof planEventSchema, WirePlanEvent>;
export type PlanEventKind = PlanEvent["kind"];
export type PlanFeedEntry = ValidatedWire<
  typeof planFeedEntrySchema,
  WirePlanFeedEntry
>;
export type PlanRecord = z.infer<typeof planRecordSchema>;
