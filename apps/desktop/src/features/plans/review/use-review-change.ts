import { useState } from "react";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  planReviewsClient,
  type PlanReview,
  type PlanReviewChange,
} from "@/lib/api/plan-reviews";
import { useWrote } from "@/lib/workspace-reads";

/** One change to a Plan's review, then every view of it read again. */
export function useReviewChange(planId: string) {
  const wrote = useWrote();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);

  async function change(
    next: PlanReviewChange,
    action: string,
  ): Promise<PlanReview | null> {
    setBusy(true);
    setFailure(null);
    try {
      const review = await planReviewsClient.change(planId, next);
      void wrote();
      return review;
    } catch (reason) {
      setFailure(describeFailure(reason, action));
      return null;
    } finally {
      setBusy(false);
    }
  }

  return { change, busy, failure };
}
