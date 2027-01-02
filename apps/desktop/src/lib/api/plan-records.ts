import { g, type Infer } from "@/lib/wire-guard";
import { attachmentSchema } from "./attachments";
import { evidencePageSchema, evidenceSchema } from "./client-evidence-schemas";
import { latestUpdateSchema } from "./progress";
import type { PlanEvent as WirePlanEvent } from "./bindings/PlanEvent";
import type { PlanFeedEntry as WirePlanFeedEntry } from "./bindings/PlanFeedEntry";
import type { PlanUpdate as WirePlanUpdate } from "./bindings/PlanUpdate";
import type { ValidatedWire } from "./validated-wire";

export const updateDetailsSchema = g.object({
  heading: g.string(),
  trashed: g.boolean(),
  attached: g.boolean(),
});

export const planUpdateSchema = g.object({
  id: g.string(),
  plan_id: g.string(),
  brief: g.string(),
  reported_at: g.string(),
  updated_at: g.string(),
  editing_agent: g.string().nullable(),
  supporting_document_id: g.string().nullable(),
  details: updateDetailsSchema.nullable(),
});

const planEventCommon = {
  id: g.string(),
  plan_id: g.string(),
  occurred_at: g.string(),
  editing_agent: g.string().nullable(),
};

export const planEventSchema = g.discriminatedUnion("kind", [
  g.object({
    ...planEventCommon,
    kind: g.literal("plan_renamed"),
    from: g.string(),
    to: g.string(),
  }),
  g.object({ ...planEventCommon, kind: g.literal("plan_purpose_changed") }),
  g.object({
    ...planEventCommon,
    kind: g.literal("plan_review_chosen"),
    once: g.boolean(),
  }),
  g.object({ ...planEventCommon, kind: g.literal("plan_result_accepted") }),
  g.object({
    ...planEventCommon,
    kind: g.literal("plan_change_asked"),
    reference: g.string(),
  }),
  g.object({
    ...planEventCommon,
    kind: g.literal("plan_spec_changed"),
    from: g.string().nullable(),
    to: g.string().nullable(),
    to_heading: g.string().nullable(),
  }),
  g.object({
    ...planEventCommon,
    kind: g.literal("plan_archived_or_reactivated"),
    archived: g.boolean(),
  }),
  g.object({
    ...planEventCommon,
    kind: g.literal("plan_evidence_changed"),
    evidence_kind: evidenceSchema.shape.kind,
    name: g.string(),
    added: g.boolean(),
  }),
]);

export const planFeedEntrySchema = g.discriminatedUnion("type", [
  g.object({ type: g.literal("authored"), update: planUpdateSchema }),
  g.object({ type: g.literal("automatic"), event: planEventSchema }),
]);

export const planRecordSchema = g.object({
  plan_id: g.string(),
  latest_update: latestUpdateSchema.nullable(),
  update_count: g.number().int().nonnegative(),
  event_count: g.number().int().nonnegative(),
  seen_through: g.string().nullable(),
  unread: g.boolean(),
  evidence: evidencePageSchema,
  files: g.array(attachmentSchema),
});

export type PlanUpdate = ValidatedWire<typeof planUpdateSchema, WirePlanUpdate>;
export type PlanEvent = ValidatedWire<typeof planEventSchema, WirePlanEvent>;
export type PlanEventKind = PlanEvent["kind"];
export type PlanFeedEntry = ValidatedWire<
  typeof planFeedEntrySchema,
  WirePlanFeedEntry
>;
export type PlanRecord = Infer<typeof planRecordSchema>;
