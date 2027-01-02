import {
  planReviewsClient,
  type PlanChangeTarget,
} from "@/lib/api/plan-reviews";
import { read } from "@/lib/workspace-reads";

/** How one Plan is reviewed, its report and your answer. */
export const planReviewRead = read({
  key: "plan-review",
  call: (planId: string) => planReviewsClient.show(planId),
  failure: "load how you review this Plan",
});

/** Reports waiting for your answer, shown in the Inbox. */
export const waitingPlanReportsRead = read({
  key: "waiting-plan-reports",
  call: () => planReviewsClient.waiting(),
  failure: "list the reports waiting for you",
});

/** The reports this computer may start by itself. */
export const reportSwitchesRead = read({
  key: "plan-report-switches",
  call: () => planReviewsClient.switches(),
  failure: "list the reports that start by themselves",
});

/** Where a request for a change goes. */
export const planChangeRouteRead = read({
  key: "plan-change-route",
  call: ({ planId, target }: { planId: string; target: PlanChangeTarget }) =>
    planReviewsClient.route(planId, target),
  failure: "see who gets your request",
});
