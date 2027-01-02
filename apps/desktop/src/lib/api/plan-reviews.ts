import { invoke } from "@/lib/api/bridge-failure";
import { g } from "@/lib/wire-guard";
import type { PlanReview as WirePlanReview } from "./bindings/PlanReview";
import type { PlanReviewChange } from "./bindings/PlanReviewChange";
import type { WaitingPlanReport as WireWaitingPlanReport } from "./bindings/WaitingPlanReport";
import type { ValidatedWire } from "./validated-wire";

export type { PlanReviewChange };

const openTicketSchema = g.object({
  reference: g.string(),
  title: g.string(),
  once: g.enum(["closes", "waits", "always_asks", "unchecked"]),
});

const reportSchema = g.object({
  id: g.string(),
  update_id: g.string(),
  brief: g.string(),
  written_at: g.string(),
  agent: g.string().nullable(),
  tickets: g.array(
    g.object({
      id: g.string(),
      reference: g.string(),
      visit: g.string(),
      closed_by: g.string().optional(),
    }),
  ),
  version: g.array(g.string()),
  current: g.boolean(),
});

const reviewSchema = g.object({
  plan_id: g.string(),
  once: g.boolean(),
  agent: g.string().nullable(),
  can_choose: g.boolean(),
  open: g.array(openTicketSchema),
  done: g.number().int().nonnegative(),
  report: reportSchema.nullable(),
  accepted: g
    .object({
      id: g.string(),
      report: g.string(),
      accepted_at: g.string(),
      version: g.array(g.string()),
    })
    .nullable(),
  changed: g
    .object({ opened: g.array(g.string()), newer_work: g.boolean() })
    .nullable(),
});

const waitingSchema = g.array(
  g.object({
    plan_id: g.string(),
    plan_name: g.string(),
    report: g.string(),
    brief: g.string(),
    written_at: g.string(),
  }),
);

export type PlanReview = ValidatedWire<typeof reviewSchema, WirePlanReview>;
export type OpenPlanTicket = PlanReview["open"][number];
export type PlanReport = NonNullable<PlanReview["report"]>;
export type WaitingPlanReport = ValidatedWire<
  typeof waitingSchema,
  WireWaitingPlanReport[]
>[number];

export const planReviewsClient = {
  async show(planId: string): Promise<PlanReview> {
    return reviewSchema.parse(await invoke("plan_review", { planId }));
  },
  async change(
    planId: string,
    change: PlanReviewChange,
    requestId: string = crypto.randomUUID(),
  ): Promise<PlanReview> {
    return reviewSchema.parse(
      await invoke("change_plan_review", { requestId, planId, change }),
    );
  },
  async waiting(): Promise<WaitingPlanReport[]> {
    return waitingSchema.parse(await invoke("waiting_plan_reports"));
  },
};
