import { reviewSchema } from "./plan-reviews";
import { projectStatusRefSchema } from "@/lib/api/project-status-ref";
import { invoke } from "@/lib/api/bridge-failure";
import { ticketStatuses } from "@/lib/statuses";
import { g, type Infer } from "@/lib/wire-guard";
import { attachmentSchema } from "./attachments";
import { ticketSchema } from "./client";
import {
  evidencePageSchema,
  evidenceSchema,
  type Evidence,
  type EvidenceInput,
} from "./client-evidence-schemas";
import {
  planFeedEntrySchema,
  planRecordSchema,
  planUpdateSchema,
  type PlanFeedEntry,
  type PlanRecord,
  type PlanUpdate,
} from "./plan-records";
import { latestUpdateSchema } from "./progress";

const planSchema = g.object({
  id: g.string(),
  name: g.string(),
  archived: g.boolean(),
  purpose: g.string().default(""),
});

const workGroupSchema = g.enum([
  "In review",
  "In progress",
  "Ready",
  "Blocked",
  "Held by source",
  "Done",
  "Not counted",
]);

const workBlockerSchema = ticketSchema.shape.prerequisites.element.extend({
  inside_plan: g.boolean(),
});

const workMemberSchema = g.object({
  group: workGroupSchema,
  unblocks: g.number().int().nonnegative(),
  waits_on: g.array(workBlockerSchema),
  section_order: g.number().int().nonnegative(),
  strip_order: g.number().int().nonnegative().nullable(),
});

const workSummarySchema = g.object({
  ready: g.number().int().nonnegative(),
  blocked: g.number().int().nonnegative(),
  wrap_up: g.boolean(),
  updated_at: g.string().nullable(),
  latest_activity_at: g.iso.datetime({ offset: true }).nullable(),
});

const flowSchema = g.object({
  members: g.array(
    g.object({
      reference: g.string(),
      title: g.string(),
      status: g.enum(ticketStatuses),
      project_status: projectStatusRefSchema.optional(),
      availability: g.enum(["Ready", "Blocked"]).nullable(),
    }),
  ),
  work: g
    .object({
      lanes: g.tuple([
        g.array(g.string()),
        g.array(g.string()),
        g.array(g.string()),
      ]),
      edges: g.array(g.object({ blocker: g.string(), dependent: g.string() })),
      undrawn: g.number().int().nonnegative(),
      tickets: g.record(
        g.string(),
        g.object({
          waits_on: g.array(workBlockerSchema),
          blocks: g.array(g.string()),
          cycle: g.boolean(),
        }),
      ),
    })
    .nullable(),
  omitted: g.boolean(),
});

const viewSchema = g.object({
  plan: g.object({
    ...planSchema.shape,
    spec_document_id: g.string().nullable().default(null),
  }),
  documents: g
    .array(
      g.object({
        id: g.string(),
        heading: g.string(),
        trashed: g.boolean(),
        origin_ticket: g.string().nullish(),
      }),
    )
    .default([]),
  counts: g.object({
    todo: g.number(),
    in_progress: g.number(),
    in_review: g.number(),
    done: g.number(),
    canceled: g.number(),
    duplicate: g.number().default(0),
  }),
  latest_updates: g.record(g.string(), latestUpdateSchema).default({}),
  status_since: g
    .record(g.string(), g.iso.datetime({ offset: true }))
    .default({}),
  pull_request: g.string().nullable().default(null),
  work: g
    .object({
      members: g.record(g.string(), workMemberSchema),
      wrap_up: g.array(g.string()).nullable(),
    })
    .nullable()
    .default(null),
  work_summary: workSummarySchema.nullable().default(null),
  /** Sent with the Overview of a Plan that has a review card. */
  review: reviewSchema.optional(),
  members: g.array(
    g.object({
      id: ticketSchema.shape.id.optional(),
      reference: g.string(),
      title: g.string(),
      status: g.string(),
      project_status: projectStatusRefSchema.optional(),
      project_id: g.string().nullable(),
      availability: g.string().nullable().default(null),
      prerequisites: ticketSchema.shape.prerequisites.default([]),
      parent: ticketSchema.shape.parent.default(null),
      children: ticketSchema.shape.children.default([]),
      updated_at: ticketSchema.shape.updated_at,
      latest_update: ticketSchema.shape.latest_update,
    }),
  ),
});

const activityCommon = {
  reference: g.string(),
  title: g.string(),
  timestamp: g.iso.datetime({ offset: true }),
  editing_agent: g.string().nullable(),
};
const activityStatus = g.enum(ticketStatuses);
const activitySchema = g.array(
  g.discriminatedUnion("kind", [
    g.object({
      ...activityCommon,
      kind: g.literal("status"),
      from: activityStatus,
      to: activityStatus,
      from_project_status: projectStatusRefSchema.optional(),
      to_project_status: projectStatusRefSchema.optional(),
    }),
    g.object({ ...activityCommon, kind: g.literal("joined") }),
    g.object({
      ...activityCommon,
      kind: g.literal("update"),
      brief: g.string(),
    }),
  ]),
);

const filesSchema = g.array(
  g.object({
    reference: g.string(),
    title: g.string(),
    status: g.enum(ticketStatuses),
    project_status: projectStatusRefSchema.optional(),
    files: g.array(attachmentSchema).min(1),
  }),
);

export type Plan = Infer<typeof planSchema>;
export type View = Infer<typeof viewSchema>;
export type PlanCounts = View["counts"];
export type PlanWorkGroup = Infer<typeof workGroupSchema>;
export type PlanWorkMember = Infer<typeof workMemberSchema>;
export type PlanWorkSummary = Infer<typeof workSummarySchema>;
export type PlanFlowSnapshot = Infer<typeof flowSchema>;
export type PlanActivity = Infer<typeof activitySchema>[number];
export type PlanTicketFiles = Infer<typeof filesSchema>[number];

export const plansLazyParsers = {
  files: (reply: unknown) => filesSchema.parse(reply),
  activity: (reply: unknown) => activitySchema.parse(reply),
  flow: (reply: unknown) => flowSchema.parse(reply),
  view: (reply: unknown) => viewSchema.parse(reply),
  plan: (reply: unknown) => planSchema.parse(reply),
  record: (reply: unknown) => planRecordSchema.parse(reply),
  evidencePage: (reply: unknown) => evidencePageSchema.parse(reply),
  recordFeed: (reply: unknown) => g.array(planFeedEntrySchema).parse(reply),
  update: (reply: unknown) => planUpdateSchema.parse(reply),
  nullableUpdate: (reply: unknown) => planUpdateSchema.nullable().parse(reply),
  evidence: (reply: unknown) => evidenceSchema.parse(reply),
};

export const plansLazyClient = {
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
    return g.array(planFeedEntrySchema).parse(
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
  async markUpdatesUnread(planId: string, from: string): Promise<void> {
    await invoke("mark_plan_updates_unread", { planId, from });
  },
};
