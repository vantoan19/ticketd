import { useId, type ReactNode } from "react";
import { Layers } from "lucide-react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { Card, CardFooter } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import { StatusDot } from "@/components/ui/status-dot";
import { Time } from "@/components/ui/time";
import type { GroupedListItemProps } from "@/components/ui/use-grouped-list";
import { noun } from "@/lib/format";
import { usePreferences } from "@/lib/preferences";
import type { Plan } from "@/lib/api/plans";
import {
  ticketAgentRequests,
  type TicketAgent,
} from "@/features/chats/ticket-agents";
import { TicketAgentSignal } from "@/features/tickets/TicketAgentSignal";
import { PlanRing, PlanSplitBar } from "./PlanProgress";
import type { PlanIndexData } from "./plan-index-data";

function planStateWords(
  archived: boolean,
  { counts, details, documents }: PlanIndexData,
) {
  if (!counts) return "Plan details unavailable";
  const open = counts.todo + counts.in_progress + counts.in_review;
  if (archived) return open ? `${open} left open` : "All done";
  if (!open && counts.done + counts.canceled + counts.duplicate > 0)
    return counts.done
      ? "All done · ready to archive"
      : "No open tickets · ready to archive";
  if (details?.wrap_up) return "Ready to wrap up";
  const ready = details?.ready ?? 0;
  const blocked = details?.blocked ?? 0;
  const words = [
    [counts.in_review, "in review"],
    [counts.in_progress, "in progress"],
    [ready, "ready"],
    [blocked, "blocked"],
    [counts.todo - ready - blocked, "to do"],
  ] as const;
  return (
    words
      .flatMap(([count, word]) => (count > 0 ? [`${count} ${word}`] : []))
      .join(" · ") ||
    (documents
      ? `No tickets yet · ${documents} ${noun(documents, "Document")}`
      : "No tickets yet")
  );
}

export function PlanIndexRow({
  plan,
  data,
  onOpen,
  focus,
  agents,
  children,
}: {
  plan: Plan;
  data: PlanIndexData;
  onOpen: () => void;
  focus: GroupedListItemProps;
  /** The agents at work on this Plan's tickets. */
  agents?: readonly TicketAgent[] | undefined;
  children?: ReactNode;
}) {
  const { planLastLook } = usePreferences();
  const { counts, details } = data;
  const open = counts && counts.todo + counts.in_progress + counts.in_review;
  const finished =
    !open && !!counts && counts.done + counts.canceled + counts.duplicate > 0;
  const needsAttention =
    !plan.archived &&
    ((counts?.in_review ?? 0) > 0 || finished || details?.wrap_up);
  const state = planStateWords(plan.archived, data);
  const descriptionId = useId();
  const count = counts ? `${counts.done} of ${counts.done + (open ?? 0)}` : "";
  const unread =
    !plan.archived &&
    !needsAttention &&
    Date.parse(details?.latest_activity_at ?? "") >
      Date.parse(planLastLook[plan.id] ?? "");
  const description = [
    needsAttention && "Needs attention",
    unread && "Changed since you last looked",
    !!agents?.length && `${agents.length} working`,
    state,
    count && `${count} done`,
  ]
    .filter(Boolean)
    .join(". ");
  return (
    <Card variant="summary" data-archived={plan.archived || undefined}>
      <div className="plan-index-body">
        <span hidden id={descriptionId}>
          {description}
        </span>
        <div className="plan-index-title">
          {counts ? (
            <PlanRing name={plan.name} counts={counts} decorative />
          ) : (
            <Layers size={14} aria-hidden />
          )}
          {needsAttention && <StatusDot tone="attention" size={8} />}
          {unread && <StatusDot tone="unread" size={8} />}
          <span className="plan-index-name truncate">{plan.name}</span>
        </div>
        <span className="plan-index-purpose">{plan.purpose}</span>
        {counts && <PlanSplitBar name={plan.name} counts={counts} decorative />}
        <div className="plan-index-summary">
          <span>
            {agents?.length ? (
              <>
                <TicketAgentSignal
                  // One mark for each harness; the number counts the agents.
                  agents={[
                    ...new Map(
                      agents.map((agent) => [agent.harness_id, agent]),
                    ).values(),
                  ]}
                  working={`${agents.length} working`}
                  requests={ticketAgentRequests(agents)}
                />{" "}
                · {state}
              </>
            ) : (
              state
            )}
          </span>
          {count && <span className="whitespace-nowrap">{count} done</span>}
        </div>
      </div>
      <CardFooter
        leading={
          details?.updated_at && (
            <span className="plan-index-time">
              Updated <Time value={details.updated_at} />
            </span>
          )
        }
        trailing={
          <>
            {children}
            <Button
              {...focus}
              data-plan-index-open
              variant="ghost"
              size="compact"
              type="button"
              aria-label={`Open Plan ${plan.name}`}
              aria-describedby={descriptionId}
              onClick={onOpen}
            >
              <DesktopIcon name="ChevronRight" data-icon="inline-end" />
            </Button>
          </>
        }
      />
    </Card>
  );
}

export function PlanIndexRowSkeleton() {
  return (
    <Card variant="summary">
      <div className="plan-index-body">
        <div className="plan-index-title">
          <span className="plan-index-name">
            <Skeleton className="h-5 w-36 max-w-full" />
          </span>
        </div>
        <span className="plan-index-purpose">
          <Skeleton className="h-4 w-64 max-w-full" />
        </span>
        <div className="plan-index-summary">
          <span>
            <Skeleton className="h-4 w-36 max-w-full" />
          </span>
          <span>
            <Skeleton className="h-4 w-14" />
          </span>
        </div>
      </div>
      <CardFooter
        leading={
          <span className="plan-index-time">
            <Skeleton className="h-4 w-24" />
          </span>
        }
      />
    </Card>
  );
}
