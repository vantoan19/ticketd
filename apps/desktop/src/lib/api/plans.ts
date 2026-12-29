import { projectStatusRefSchema } from "@/lib/api/project-status-ref";
import { invoke, toFailure } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import { z } from "zod";
import { ticketStatuses } from "@/lib/statuses";
import { attachmentSchema } from "./attachments";
import {
  evidencePageSchema,
  evidenceSchema,
  statusCountsSchema,
  ticketSchema,
  type Evidence,
  type EvidenceInput,
} from "./client";
import {
  planFeedEntrySchema,
  planRecordSchema,
  planUpdateSchema,
  type PlanFeedEntry,
  type PlanRecord,
  type PlanUpdate,
} from "./plan-records";
import { latestUpdateSchema } from "./progress";
const planSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    name: z.string(),
    archived: z.boolean(),
    purpose: z.string().default(""),
  }),
);
const activePlanCountsSchema = lazySchema(() => {
  const outcome = z.union([
    statusCountsSchema.omit({ counted: true, total: true }),
    z
      .object({ code: z.literal("failed"), message: z.string() })
      .transform(toFailure),
  ]);
  return z.record(
    z.string().min(1),
    z.unknown().transform((value) => {
      const parsed = outcome.safeParse(value);
      return parsed.success ? parsed.data : new Error(parsed.error.message);
    }),
  );
});
const workGroupSchema = lazySchema(() =>
  z.enum([
    "In review",
    "In progress",
    "Ready",
    "Blocked",
    "Held by source",
    "Done",
    "Not counted",
  ]),
);
const workBlockerSchema = lazySchema(() =>
  ticketSchema.shape.prerequisites.element.extend({
    inside_plan: z.boolean(),
  }),
);
const workMemberSchema = lazySchema(() =>
  z.object({
    group: workGroupSchema,
    unblocks: z.number().int().nonnegative(),
    waits_on: z.array(workBlockerSchema),
    section_order: z.number().int().nonnegative(),
    strip_order: z.number().int().nonnegative().nullable(),
  }),
);
const workSummarySchema = lazySchema(() =>
  z.object({
    ready: z.number().int().nonnegative(),
    blocked: z.number().int().nonnegative(),
    wrap_up: z.boolean(),
    updated_at: z.string().nullable(),
    latest_activity_at: z.iso.datetime({ offset: true }).nullable(),
  }),
);
const flowSchema = lazySchema(() =>
  z.object({
    members: z.array(
      z.object({
        reference: z.string(),
        title: z.string(),
        status: z.enum(ticketStatuses),
        project_status: projectStatusRefSchema.optional(),
        availability: z.enum(["Ready", "Blocked"]).nullable(),
      }),
    ),
    work: z
      .object({
        lanes: z.tuple([
          z.array(z.string()),
          z.array(z.string()),
          z.array(z.string()),
        ]),
        edges: z.array(
          z.object({ blocker: z.string(), dependent: z.string() }),
        ),
        undrawn: z.number().int().nonnegative(),
        tickets: z.record(
          z.string(),
          z.object({
            waits_on: z.array(workBlockerSchema),
            blocks: z.array(z.string()),
            cycle: z.boolean(),
          }),
        ),
      })
      .nullable(),
    omitted: z.boolean(),
  }),
);
const viewSchema = lazySchema(() =>
  z.object({
    plan: z.object({
      ...planSchema.shape,
      spec_document_id: z.string().nullable().default(null),
    }),
    documents: z
      .array(
        z.object({
          id: z.string(),
          heading: z.string(),
          trashed: z.boolean(),
          origin_ticket: z.string().nullish(),
        }),
      )
      .default([]),
    counts: z.object({
      todo: z.number(),
      in_progress: z.number(),
      in_review: z.number(),
      done: z.number(),
      canceled: z.number(),
      duplicate: z.number().default(0),
    }),
    latest_updates: z.record(z.string(), latestUpdateSchema).default({}),
    status_since: z
      .record(z.string(), z.iso.datetime({ offset: true }))
      .default({}),
    pull_request: z.string().nullable().default(null),
    work: z
      .object({
        members: z.record(z.string(), workMemberSchema),
        wrap_up: z.array(z.string()).nullable(),
      })
      .nullable()
      .default(null),
    work_summary: workSummarySchema.nullable().default(null),
    members: z.array(
      z.object({
        id: ticketSchema.shape.id.optional(),
        reference: z.string(),
        title: z.string(),
        status: z.string(),
        project_status: projectStatusRefSchema.optional(),
        project_id: z.string().nullable(),
        availability: z.string().nullable().default(null),
        prerequisites: ticketSchema.shape.prerequisites.default([]),
        parent: ticketSchema.shape.parent.default(null),
        children: ticketSchema.shape.children.default([]),
        updated_at: ticketSchema.shape.updated_at,
        latest_update: ticketSchema.shape.latest_update,
      }),
    ),
  }),
);

const activitySchema = lazySchema(() => {
  const common = {
    reference: z.string(),
    title: z.string(),
    timestamp: z.iso.datetime({ offset: true }),
    editing_agent: z.string().nullable(),
  };
  const status = z.enum(ticketStatuses);
  return z.array(
    z.discriminatedUnion("kind", [
      z.object({
        ...common,
        kind: z.literal("status"),
        from: status,
        to: status,
        from_project_status: projectStatusRefSchema.optional(),
        to_project_status: projectStatusRefSchema.optional(),
      }),
      z.object({ ...common, kind: z.literal("joined") }),
      z.object({ ...common, kind: z.literal("update"), brief: z.string() }),
    ]),
  );
});

const filesSchema = lazySchema(() =>
  z.array(
    z.object({
      reference: z.string(),
      title: z.string(),
      status: z.enum(ticketStatuses),
      project_status: projectStatusRefSchema.optional(),
      files: z.array(attachmentSchema).min(1),
    }),
  ),
);

export type Plan = z.infer<typeof planSchema>;
export type View = z.infer<typeof viewSchema>;
export type PlanCounts = View["counts"];
export type PlanWorkGroup = z.infer<typeof workGroupSchema>;
export type PlanWorkMember = z.infer<typeof workMemberSchema>;
export type PlanWorkSummary = z.infer<typeof workSummarySchema>;
export type PlanFlowSnapshot = z.infer<typeof flowSchema>;
export type PlanActivity = z.infer<typeof activitySchema>[number];
export type PlanTicketFiles = z.infer<typeof filesSchema>[number];
export const plansClient = {
  async activeCounts(ids: string[]) {
    return activePlanCountsSchema.parse(
      await invoke("active_plan_counts", { ids }),
    );
  },
  async files(id: string) {
    return filesSchema.parse(await invoke("plan_files", { id }));
  },
  async openPullRequest(id: string, url: string) {
    await invoke("open_plan_pull_request", { id, url });
  },
  async activity(id: string, limit: number) {
    return activitySchema.parse(await invoke("plan_activity", { id, limit }));
  },
  async setDocument(planId: string, documentId: string, present: boolean) {
    await invoke("set_plan_document", {
      planId,
      documentId,
      present,
      requestId: crypto.randomUUID(),
    });
  },
  async setSpec(planId: string, documentId: string | null) {
    await invoke("set_plan_spec", {
      planId,
      documentId,
      requestId: crypto.randomUUID(),
    });
  },
  async flow(id: string) {
    return flowSchema.parse(await invoke("plan_flow", { id }));
  },
  async index(id: string) {
    return viewSchema.parse(
      await invoke("show_plan", {
        id,
        limit: 0,
        offset: 0,
        includeMembers: false,
        workSummary: true,
      }),
    );
  },
  async show(id: string, limit?: number, offset = 0, includeMembers = true) {
    return viewSchema.parse(
      await invoke("show_plan", {
        id,
        ...(limit !== undefined && { limit, offset }),
        ...(!includeMembers && { includeMembers }),
      }),
    );
  },
  async create(name: string) {
    return planSchema.parse(await invoke("create_plan", { name }));
  },
  async change(id: string, name: string | null, archived: boolean | null) {
    await invoke("change_plan", { id, name, archived });
  },
  async setPurpose(id: string, purpose: string) {
    await invoke("set_plan_purpose", { id, purpose });
  },
  async setMember(reference: string, plan: string | null) {
    await invoke("set_plan", { reference, plan });
  },
  async record(planId: string): Promise<PlanRecord> {
    return planRecordSchema.parse(await invoke("plan_record", { planId }));
  },
  async evidencePage(planId: string, offset: number) {
    return evidencePageSchema.parse(
      await invoke("plan_evidence_page", { planId, offset }),
    );
  },
  async recordFeed(
    planId: string,
    limit: number,
    offset = 0,
    updatesOnly?: boolean,
  ): Promise<PlanFeedEntry[]> {
    return z.array(planFeedEntrySchema).parse(
      await invoke("plan_record_feed", {
        planId,
        limit,
        offset,
        ...(updatesOnly !== undefined && { updatesOnly }),
      }),
    );
  },
  async update(planId: string, id: string): Promise<PlanUpdate | null> {
    return planUpdateSchema
      .nullable()
      .parse(await invoke("get_plan_update", { planId, id }));
  },
  async addUpdate(
    planId: string,
    brief: string,
    details?: string | null,
    existingDocumentId?: string | null,
  ): Promise<PlanUpdate> {
    return planUpdateSchema.parse(
      await invoke("add_plan_update", {
        planId,
        brief,
        details: details ?? null,
        existingDocumentId: existingDocumentId ?? null,
        requestId: crypto.randomUUID(),
      }),
    );
  },
  async editUpdate(
    planId: string,
    id: string,
    brief: string,
  ): Promise<PlanUpdate> {
    return planUpdateSchema.parse(
      await invoke("edit_plan_update", {
        planId,
        id,
        patch: { brief },
        requestId: crypto.randomUUID(),
      }),
    );
  },
  async deleteUpdate(planId: string, id: string): Promise<void> {
    await invoke("delete_plan_update", {
      planId,
      id,
      requestId: crypto.randomUUID(),
    });
  },
  async addEvidence(
    planId: string,
    input: EvidenceInput,
    requestId: string,
  ): Promise<Evidence> {
    return evidenceSchema.parse(
      await invoke("add_plan_evidence", {
        planId,
        input,
        requestId,
      }),
    );
  },
  async editEvidence(
    planId: string,
    id: string,
    input: EvidenceInput,
    requestId: string,
  ): Promise<Evidence> {
    return evidenceSchema.parse(
      await invoke("edit_plan_evidence", {
        planId,
        id,
        input,
        requestId,
      }),
    );
  },
  async deleteEvidence(
    planId: string,
    id: string,
    requestId: string,
  ): Promise<void> {
    await invoke("delete_plan_evidence", {
      planId,
      id,
      requestId,
    });
  },
  async setFile(
    planId: string,
    attachmentId: string,
    present: boolean,
  ): Promise<void> {
    await invoke("set_plan_attachment", {
      planId,
      attachmentId,
      present,
      requestId: crypto.randomUUID(),
    });
  },
  async markUpdatesRead(planId: string, through: string): Promise<void> {
    await invoke("mark_plan_updates_read", { planId, through });
  },
};
