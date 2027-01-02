import { invoke } from "@/lib/api/bridge-failure";
import { g } from "@/lib/wire-guard";
import type { PlanChangeRoute as WirePlanChangeRoute } from "./bindings/PlanChangeRoute";
import type { PlanChangeTarget } from "./bindings/PlanChangeTarget";
import type { PlanReview as WirePlanReview } from "./bindings/PlanReview";
import type { PlanReviewChange } from "./bindings/PlanReviewChange";
import type { ReportSwitch as WireReportSwitch } from "./bindings/ReportSwitch";
import type { WaitingPlanReport as WireWaitingPlanReport } from "./bindings/WaitingPlanReport";
import type { ValidatedWire } from "./validated-wire";

export type { PlanChangeTarget, PlanReviewChange };
export type PlanChangeRoute = ValidatedWire<
  typeof routeSchema,
  WirePlanChangeRoute
>;

const openTicketSchema = g.object({
  reference: g.string(),
  title: g.string(),
  once: g.enum(["closes", "waits", "always_asks", "unchecked"]),
});

const requestSchema = g.object({
  id: g.string(),
  words: g.string(),
  reference: g.string(),
  asked_at: g.string(),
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
  newer_work: g.boolean(),
  points: g.array(
    g.object({
      met: g.enum(["met", "failed", "not_tried"]),
      asked: g.string(),
      proof: g.string(),
      ticket: g.string().optional(),
      file: g.string().optional(),
    }),
  ),
  not_tried: g.array(g.string()),
  asked: requestSchema.nullable(),
});

export const reviewSchema = g.object({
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
  request: requestSchema.nullable(),
  writing: g
    .object({
      run: g.string(),
      chat_id: g.string().optional(),
      stopped: g.string().optional(),
      starting: g.boolean(),
    })
    .nullable(),
  starts_here: g.boolean(),
});

const routeSchema = g.object({
  step: g.string().nullable(),
  agent: g.string().nullable(),
  starts_by_itself: g.boolean(),
});

const waitingSchema = g.array(
  g.object({
    plan_id: g.string(),
    plan_name: g.string(),
    report: g.string(),
    brief: g.string(),
    written_at: g.string(),
    agent: g.string().nullable(),
  }),
);

const switchSchema = g.array(
  g.object({
    plan_id: g.string(),
    plan: g.string(),
    agent: g.string(),
    on: g.boolean(),
  }),
);

export type ReportSwitch = ValidatedWire<
  typeof switchSchema,
  WireReportSwitch[]
>[number];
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
  /** Where a request goes, before it is sent. */
  async route(
    planId: string,
    target: PlanChangeTarget,
  ): Promise<PlanChangeRoute> {
    return routeSchema.parse(
      await invoke("plan_change_route", { planId, target }),
    );
  },
  /** Start the Agent that writes the report. */
  async startReport(
    planId: string,
    requestId: string = crypto.randomUUID(),
  ): Promise<void> {
    await invoke("start_plan_report", { requestId, planId });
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
  /** The reports this computer may start by itself. */
  async switches(): Promise<ReportSwitch[]> {
    return switchSchema.parse(await invoke("plan_report_switches"));
  },
  async switch(planId: string, on: boolean): Promise<void> {
    await invoke("switch_plan_report", { planId, on });
  },
  async waiting(): Promise<WaitingPlanReport[]> {
    return waitingSchema.parse(await invoke("waiting_plan_reports"));
  },
};
