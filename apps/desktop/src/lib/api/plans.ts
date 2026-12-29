import { invoke, toFailure } from "@/lib/api/bridge-failure";
import { g } from "@/lib/wire-guard";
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
  plansLazyClient,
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

let loadingLazy: Promise<typeof import("./plans-lazy")> | null = null;
function loadLazy() {
  return (loadingLazy ??= import("./plans-lazy").catch((err: unknown) => {
    loadingLazy = null;
    throw err;
  }));
}

const LAZY_METHODS = [
  "files",
  "openPullRequest",
  "activity",
  "setDocument",
  "setSpec",
  "flow",
  "index",
  "show",
  "create",
  "change",
  "setPurpose",
  "setMember",
  "record",
  "evidencePage",
  "recordFeed",
  "update",
  "addUpdate",
  "editUpdate",
  "deleteUpdate",
  "addEvidence",
  "editEvidence",
  "deleteEvidence",
  "setFile",
  "markUpdatesRead",
] as const;

const lazyForwarders: Record<string, (...args: unknown[]) => Promise<unknown>> =
  {};
for (const method of LAZY_METHODS) {
  lazyForwarders[method] = async (...args: unknown[]) => {
    const { plansLazyClient } = await loadLazy();
    const fn = plansLazyClient[method] as (...callArgs: unknown[]) => unknown;
    return fn(...args);
  };
}

const bootPlansClient = {
  async activeCounts(ids: string[]) {
    return activePlanCountsSchema.parse(
      await invoke("active_plan_counts", { ids }),
    );
  },
};

export const plansClient: typeof bootPlansClient & typeof plansLazyClient =
  Object.assign(
    lazyForwarders,
    bootPlansClient,
  ) as unknown as typeof bootPlansClient & typeof plansLazyClient;
