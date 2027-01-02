import { invoke, toFailure } from "@/lib/api/bridge-failure";
import { g } from "@/lib/wire-guard";
import type { Evidence, EvidenceInput } from "./client-evidence-schemas";
import type { PlanFeedEntry, PlanRecord, PlanUpdate } from "./plan-records";
import type {
  Plan,
  PlanActivity,
  PlanCounts,
  PlanFlowSnapshot,
  PlanTicketFiles,
  PlanWorkGroup,
  PlanWorkMember,
  PlanWorkSummary,
  View,
} from "./plans-lazy";

export type {
  Plan,
  PlanActivity,
  PlanCounts,
  PlanFlowSnapshot,
  PlanTicketFiles,
  PlanWorkGroup,
  PlanWorkMember,
  PlanWorkSummary,
  View,
};

const activePlanCountItemSchema = g.object({
  counted_statuses: g.record(g.string(), g.string()).optional(),
  project_statuses: g.record(g.string(), g.number()).optional(),
  todo: g.number().int().nonnegative(),
  in_progress: g.number().int().nonnegative(),
  in_review: g.number().int().nonnegative(),
  done: g.number().int().nonnegative(),
  canceled: g.number().int().nonnegative(),
  duplicate: g.number().int().nonnegative(),
});

const activePlanOutcomeSchema = g.union([
  activePlanCountItemSchema,
  g
    .object({ code: g.literal("failed"), message: g.string() })
    .transform(toFailure),
]);

const activePlanCountsSchema = g.record(
  g.string().min(1),
  g.unknown().transform((value) => {
    const parsed = activePlanOutcomeSchema.safeParse(value);
    return parsed.success ? parsed.data : new Error(parsed.error.message);
  }),
);

let resolvedLazy: typeof import("./plans-lazy") | null = null;
let loadingLazy: Promise<typeof import("./plans-lazy")> | null = null;
function loadLazy() {
  if (resolvedLazy) return Promise.resolve(resolvedLazy);
  return (loadingLazy ??= import("./plans-lazy")
    .then((mod) => {
      resolvedLazy = mod;
      return mod;
    })
    .catch((err: unknown) => {
      loadingLazy = null;
      throw err;
    }));
}

export function preloadPlansLazy(): Promise<void> {
  return loadLazy().then(() => {});
}

async function parseLazy<T>(
  raw: Promise<unknown>,
  parse: (
    parsers: (typeof import("./plans-lazy"))["plansLazyParsers"],
    reply: unknown,
  ) => T,
): Promise<T> {
  const loading = resolvedLazy ? null : loadLazy();
  loading?.catch(() => {});
  const reply = await raw;
  const mod = resolvedLazy ?? (await loading!);
  return parse(mod.plansLazyParsers, reply);
}

export const plansClient = {
  async activeCounts(ids: string[]) {
    return activePlanCountsSchema.parse(
      await invoke("active_plan_counts", { ids }),
    );
  },
  async files(id: string) {
    return parseLazy(invoke("plan_files", { id }), (p, r) => p.files(r));
  },
  async openPullRequest(id: string, url: string) {
    await invoke("open_plan_pull_request", { id, url });
  },
  async activity(id: string, limit: number) {
    return parseLazy(invoke("plan_activity", { id, limit }), (p, r) =>
      p.activity(r),
    );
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
    return parseLazy(invoke("plan_flow", { id }), (p, r) => p.flow(r));
  },
  async index(id: string) {
    return parseLazy(
      invoke("show_plan", {
        id,
        limit: 0,
        offset: 0,
        includeMembers: false,
        workSummary: true,
      }),
      (p, r) => p.view(r),
    );
  },
  async show(id: string, limit?: number, offset = 0, includeMembers = true) {
    return parseLazy(
      invoke("show_plan", {
        id,
        ...(limit !== undefined && { limit, offset }),
        ...(!includeMembers && { includeMembers }),
      }),
      (p, r) => p.view(r),
    );
  },
  async create(name: string) {
    return parseLazy(invoke("create_plan", { name }), (p, r) => p.plan(r));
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
    return parseLazy(invoke("plan_record", { planId }), (p, r) => p.record(r));
  },
  async evidencePage(planId: string, offset: number) {
    return parseLazy(invoke("plan_evidence_page", { planId, offset }), (p, r) =>
      p.evidencePage(r),
    );
  },
  async recordFeed(
    planId: string,
    limit: number,
    offset = 0,
    updatesOnly?: boolean,
  ): Promise<PlanFeedEntry[]> {
    return parseLazy(
      invoke("plan_record_feed", {
        planId,
        limit,
        offset,
        ...(updatesOnly !== undefined && { updatesOnly }),
      }),
      (p, r) => p.recordFeed(r),
    );
  },
  async update(planId: string, id: string): Promise<PlanUpdate | null> {
    return parseLazy(invoke("get_plan_update", { planId, id }), (p, r) =>
      p.nullableUpdate(r),
    );
  },
  async addUpdate(
    planId: string,
    brief: string,
    details?: string | null,
    existingDocumentId?: string | null,
  ): Promise<PlanUpdate> {
    return parseLazy(
      invoke("add_plan_update", {
        planId,
        brief,
        details: details ?? null,
        existingDocumentId: existingDocumentId ?? null,
        requestId: crypto.randomUUID(),
      }),
      (p, r) => p.update(r),
    );
  },
  async editUpdate(
    planId: string,
    id: string,
    brief: string,
  ): Promise<PlanUpdate> {
    return parseLazy(
      invoke("edit_plan_update", {
        planId,
        id,
        patch: { brief },
        requestId: crypto.randomUUID(),
      }),
      (p, r) => p.update(r),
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
    return parseLazy(
      invoke("add_plan_evidence", { planId, input, requestId }),
      (p, r) => p.evidence(r),
    );
  },
  async editEvidence(
    planId: string,
    id: string,
    input: EvidenceInput,
    requestId: string,
  ): Promise<Evidence> {
    return parseLazy(
      invoke("edit_plan_evidence", { planId, id, input, requestId }),
      (p, r) => p.evidence(r),
    );
  },
  async deleteEvidence(
    planId: string,
    id: string,
    requestId: string,
  ): Promise<void> {
    await invoke("delete_plan_evidence", { planId, id, requestId });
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
