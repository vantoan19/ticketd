import {
  plansClient,
  type PlanCounts,
  type PlanWorkSummary,
} from "@/lib/api/plans";
import { read, useRead } from "@/lib/workspace-reads";

export type PlanIndexData = {
  counts: PlanCounts | undefined;
  details: PlanWorkSummary | null;
};

const planIndexRead = read({
  key: "plan-index-row",
  async call(id: string): Promise<PlanIndexData> {
    const { counts, work_summary } = await plansClient.index(id);
    return { counts, details: work_summary };
  },
  failure: "load Plan details",
});

export function usePlanIndexData(id: string) {
  return useRead(planIndexRead, id);
}
