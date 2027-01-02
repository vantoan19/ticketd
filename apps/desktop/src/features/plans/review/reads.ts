import { planReviewsClient } from "@/lib/api/plan-reviews";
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
