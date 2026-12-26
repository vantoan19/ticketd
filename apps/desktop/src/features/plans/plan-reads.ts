import type { FailureDescription } from "@/lib/api/describe-failure";
import type { PlanFeedEntry, PlanRecord } from "@/lib/api/plan-records";
import { plansClient, type PlanCounts } from "@/lib/api/plans";
import {
  pagedRead,
  read,
  useReadMany,
  type BatchedRead,
} from "@/lib/workspace-reads";

export const FEED_PAGE = 20;

type FeedArgs = {
  planId: string;
  updatesOnly: boolean;
};

type EvidenceRestArgs = {
  planId: string;
  startOffset: number;
  total: number;
};

type FeedPage = {
  offset: number;
  rows: PlanFeedEntry[];
};

function feedEntryKey(entry: PlanFeedEntry): string {
  return entry.type === "authored"
    ? `authored:${entry.update.id}`
    : `automatic:${entry.event.id}`;
}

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

/** Shared read of a Plan overview and its ticket/document membership. */
export const planViewRead = read({
  key: "plan-view",
  call: (planId: string) => plansClient.show(planId),
  failure: "load this Plan's tickets",
});

/** Shared read of a Plan record header and evidence summary. */
export const planRecordRead = read({
  key: "plan-record",
  call: (planId: string) => plansClient.record(planId),
  failure: "load this Plan's record",
});

/** Shared read of a Plan's Flow columns and connections. */
export const planFlowRead = read({
  key: "plan-flow",
  call: (planId: string) => plansClient.flow(planId),
  failure: "load this Plan’s Flow",
});

/** Shared read of all remaining Plan evidence pages beyond the inline slice. */
export const planEvidenceRestRead = read({
  key: "plan-evidence-rest",
  call: async ({ planId, startOffset, total }: EvidenceRestArgs) => {
    const more: PlanRecord["evidence"]["items"] = [];
    while (startOffset + more.length < total) {
      const page = await plansClient.evidencePage(
        planId,
        startOffset + more.length,
      );
      if (page.items.length === 0) break;
      more.push(...page.items);
    }
    return more;
  },
  failure: "load the rest of the evidence",
});

/** Shared paged read of a Plan's authored updates and activity feed. */
export const planFeedRead = pagedRead({
  key: "plan-feed",
  call: async ({ planId, updatesOnly }: FeedArgs, offset) => ({
    offset,
    rows: await plansClient.recordFeed(planId, FEED_PAGE, offset, updatesOnly),
  }),
  next: (page: FeedPage) =>
    page.rows.length >= FEED_PAGE ? page.offset + FEED_PAGE : null,
  join: (pages: readonly FeedPage[]) => {
    const seen = new Set<string>();
    const joined: PlanFeedEntry[] = [];
    for (const page of pages) {
      for (const entry of page.rows) {
        const key = feedEntryKey(entry);
        if (seen.has(key)) continue;
        seen.add(key);
        joined.push(entry);
      }
    }
    return joined;
  },
  failure: "load this Plan's activity",
  more: "load more activity",
});
