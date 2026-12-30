import type { FailureDescription } from "@/lib/api/describe-failure";
import { plansClient, type PlanCounts } from "@/lib/api/plans";
import { useReadMany, type BatchedRead } from "@/lib/workspace-reads";

const planCountsRead: BatchedRead<PlanCounts> = {
  kind: "read",
  key: "plan-counts",
  limit: 500,
  call: async (ids) =>
    new Map(Object.entries(await plansClient.activeCounts(ids))),
  failure: "load Plan progress",
};

export function usePlanProgress(plans: { id: string; archived: boolean }[]) {
  const ids = plans.filter((plan) => !plan.archived).map((plan) => plan.id);
  const progress = useReadMany(planCountsRead, ids);
  return {
    value: progress.value,
    // Only the palette observes failures. Prefer one that offers Retry.
    get failure() {
      let first: FailureDescription | undefined;
      for (const id of ids) {
        const failure = progress.failure(id);
        if (failure?.action === "retry") return failure;
        first ??= failure;
      }
      return first;
    },
    async retry() {
      const failed = ids.filter(
        (id) => progress.failure(id)?.action === "retry",
      );
      await Promise.all(failed.map((id) => progress.retry(id)));
    },
  };
}
