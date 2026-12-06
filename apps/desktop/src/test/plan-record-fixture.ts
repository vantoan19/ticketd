import type {
  PlanEvent,
  PlanFeedEntry,
  PlanRecord,
  PlanUpdate,
} from "@/lib/api/plan-records";

const at = "2026-12-01T10:00:00Z";

export function planUpdateFixture(o: Partial<PlanUpdate> = {}): PlanUpdate {
  return {
    id: "update-1",
    plan_id: "plan-1",
    brief: "Finished the first pass.",
    reported_at: at,
    updated_at: at,
    editing_agent: null,
    supporting_document_id: null,
    details: null,
    ...o,
  };
}

type EventChange =
  | { kind: "plan_renamed"; from: string; to: string }
  | { kind: "plan_purpose_changed" }
  | {
      kind: "plan_spec_changed";
      from: string | null;
      to: string | null;
      to_heading: string | null;
    }
  | { kind: "plan_archived_or_reactivated"; archived: boolean }
  | {
      kind: "plan_evidence_changed";
      evidence_kind: Extract<
        PlanEvent,
        { kind: "plan_evidence_changed" }
      >["evidence_kind"];
      name: string;
      added: boolean;
    };

type EventBase = Pick<
  PlanEvent,
  "id" | "plan_id" | "occurred_at" | "editing_agent"
>;

export function planEventFixture(
  change: EventChange,
  o: Partial<EventBase> = {},
): PlanEvent {
  return {
    id: "event-1",
    plan_id: "plan-1",
    occurred_at: at,
    editing_agent: null,
    ...o,
    ...change,
  } as PlanEvent;
}

export function planRecordFixture(o: Partial<PlanRecord> = {}): PlanRecord {
  return {
    plan_id: "plan-1",
    latest_update: null,
    update_count: 0,
    event_count: 0,
    seen_through: null,
    unread: false,
    evidence: {
      items: [],
      total: 0,
      ordinary_total: 0,
      proof: [],
      pull_requests: [],
    },
    files: [],
    ...o,
  };
}

export function planFeedFixture(
  entries: (PlanUpdate | PlanEvent)[],
): PlanFeedEntry[] {
  return entries.map((entry): PlanFeedEntry =>
    "kind" in entry
      ? { type: "automatic", event: entry }
      : { type: "authored", update: entry },
  );
}

/** Answers the Plan record commands for an `invoke` mock; other commands return undefined. */
export function planRecordBridge({
  record = planRecordFixture(),
  feed = [],
}: {
  record?: PlanRecord;
  feed?: PlanFeedEntry[];
} = {}): (cmd: string, args?: unknown) => unknown | undefined {
  return (cmd, args) => {
    const {
      limit = feed.length,
      offset = 0,
      updatesOnly,
    } = (args ?? {}) as {
      limit?: number;
      offset?: number;
      updatesOnly?: boolean;
    };
    switch (cmd) {
      case "plan_record":
        return record;
      case "plan_record_feed":
        return feed
          .filter((entry) => !updatesOnly || entry.type === "authored")
          .slice(offset, offset + limit);
      case "get_plan_update": {
        const id = (args as { id?: string } | undefined)?.id;
        for (const entry of feed) {
          if (entry.type === "authored" && entry.update.id === id) {
            return entry.update;
          }
        }
        return null;
      }
      default:
        return undefined;
    }
  };
}
