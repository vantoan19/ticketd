import type { ReactNode } from "react";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { Skeleton } from "@/components/ui/skeleton";
import { Tooltip } from "@/components/ui/tooltip";
import { WaitingGate } from "@/components/ui/waiting";
import type { Project } from "@/lib/api/client";
import type { RecordClickOptions } from "@/features/tabs/record-tab-navigation";
import type { Plan, PlanTicketFiles, View } from "@/lib/api/plans";
import { compactAgo, formatDateTime } from "@/lib/format";
import { useNow } from "@/lib/use-now";
import { useWaitingDelay } from "@/lib/waiting";
import { Visibility } from "@/lib/workspace-reads";
import { PlanEmptyState } from "./PlanEmptyState";
import { PlanOverviewChanges } from "./PlanOverviewChanges";
import { PlanOverviewFiles } from "./PlanOverviewFiles";
import { PlanOverviewSections } from "./PlanOverviewSections";
import { PlanOverviewStrip } from "./PlanOverviewStrip";
import type { ReportPlanActivity } from "./plan-last-look";
import type { PlanOverviewWork } from "./plan-overview-work";
import { usePlanOverviewFiles } from "./usePlanOverviewFiles";
import type { PlanViewState } from "./usePlanView";
import "./plan-overview-split.css";

const NO_FILES: ReadonlyMap<string, PlanTicketFiles> = new Map();

/**
 * The Tickets companion rail: only the Plan's member tickets and what changed
 * on them. Plan updates, Plan evidence and Plan files live in the record
 * column and never appear here (zero mixing). Beside an open ticket this same
 * content is the #670 navigator.
 */
export function PlanTicketsRail({
  plan,
  state,
  work,
  projects,
  plans,
  selected,
  onOpen,
  activityVisible,
  onActivitySeen,
  failureHere,
  head = null,
  page = false,
  lead = null,
}: {
  plan: Plan;
  state: PlanViewState;
  work: PlanOverviewWork | null;
  projects: readonly Project[];
  /** The Plans a ticket row's menu can move it to. */
  plans: readonly Plan[];
  selected: string | null;
  onOpen: (
    reference: string,
    trigger?: HTMLElement,
    options?: RecordClickOptions,
  ) => void;
  /** Whether "Since you last looked" is on screen, so it may mark itself seen. */
  activityVisible: boolean;
  onActivitySeen: ReportPlanActivity;
  /** Show a load failure with no data here, when the record column is not on screen. */
  failureHere: boolean;
  /** The Plan's title and purpose, which lead the Tickets page. */
  head?: ReactNode;
  /**
   * The Tickets page (Design v4): the title, then the tickets grouped by
   * status, with "Since you last looked" only when something moved. Progress
   * and Ticket files are Details' (Progress, Files from tickets). Beside an
   * open ticket this is the navigator and keeps all of them.
   */
  page?: boolean;
  /** What leads the tickets on the Tickets page, such as the wrap-up offer. */
  lead?: ReactNode;
}) {
  const { view, loadError, reload } = state;
  const files = usePlanOverviewFiles(
    view?.members.length ? plan.id : null,
    work,
  );
  const waiting = useWaitingDelay(!loadError && (!view || !work), plan.id);
  if (!view || !work)
    return loadError ? (
      failureHere ? (
        <>
          {head}
          <FailureState failure={loadError} onRetry={reload} />
        </>
      ) : null
    ) : (
      <>
        {head}
        <WaitingGate when={waiting}>
          <div
            className="plan-overview-loading"
            role="status"
            aria-label="Loading tickets"
          >
            <Skeleton className="h-6 w-32" />
            <div className="plan-overview-strip" aria-hidden="true">
              <div className="plan-overview-strip-track">
                <Skeleton className="h-full w-full" />
              </div>
            </div>
            <div className="plan-overview-loading-rows" aria-hidden="true">
              {[1, 2, 3].map((row) => (
                <div className="plan-overview-loading-row" key={row}>
                  <Skeleton className="h-4" />
                  <Skeleton className="h-4" />
                  <Skeleton className="h-4" />
                </div>
              ))}
            </div>
          </div>
        </WaitingGate>
      </>
    );
  return (
    <>
      {head}
      {lead}
      {loadError && (
        <FailureAlert failure={loadError} onRetry={reload} size="compact" />
      )}
      {view.members.length > 0 ? (
        <>
          {!page && (
            <div className="plan-overview-progress">
              <PlanOverviewProgress
                view={view}
                work={work}
                strip={
                  <PlanOverviewStrip
                    strip={work.strip}
                    selected={selected}
                    onOpen={onOpen}
                  />
                }
              />
            </div>
          )}
          <PlanOverviewSections
            planId={plan.id}
            plans={plans}
            work={work}
            updates={view.latest_updates}
            statusSince={view.status_since}
            projects={projects}
            selected={selected}
            onOpen={onOpen}
            files={page ? NO_FILES : files.byTicket}
            onOpenFiles={files.openGroup}
          />
        </>
      ) : (
        <PlanEmptyState
          variant="overview"
          view={view}
          onAdd={() => state.setAdding(true)}
        />
      )}
      <Visibility hidden={!activityVisible}>
        <PlanOverviewChanges
          plan={view.plan.id === plan.id ? view.plan : plan}
          members={view.members}
          projects={projects}
          plans={plans}
          selected={selected}
          onOpen={onOpen}
          onSeen={onActivitySeen}
        />
      </Visibility>
      {!page && view.members.length > 0 && (
        <PlanOverviewFiles
          archived={view.plan.archived}
          state={files}
          onOpenTicket={onOpen}
        />
      )}
    </>
  );
}

export function PlanOverviewProgress({
  view,
  work,
  strip,
}: {
  view: View;
  work: PlanOverviewWork;
  /** The strip, which sits between the count and the legend. */
  strip: ReactNode;
}) {
  const { counts } = view;
  const now = useNow();
  const words = [
    { count: counts.in_review, label: "in review", status: "review" },
    { count: counts.in_progress, label: "in progress", status: "progress" },
    { count: work.sections.ready.length, label: "ready", status: "ready" },
    {
      count: work.sections.blocked.length,
      label: "blocked",
      status: "blocked",
    },
    {
      count: work.sections.held.length,
      label: "held by source",
      status: "held",
    },
  ];
  let newest: { timestamp: string; epoch: number } | undefined;
  for (const member of view.members) {
    for (const timestamp of [
      member.updated_at,
      member.latest_update?.reported_at,
    ]) {
      if (!timestamp) continue;
      const epoch = Date.parse(timestamp);
      if (Number.isFinite(epoch) && (!newest || epoch > newest.epoch))
        newest = { timestamp, epoch };
    }
  }
  const age = newest && compactAgo(newest.timestamp, now);
  const moved =
    age === "now"
      ? "just now"
      : age && /^\d+[mhd]$/.test(age)
        ? `${age} ago`
        : age;
  return (
    <>
      <div className="plan-overview-progress-line">
        <span className="plan-overview-progress-count">
          {counts.done} of{" "}
          {counts.done + counts.todo + counts.in_review + counts.in_progress}{" "}
          done
        </span>
        {newest && moved && (
          <Tooltip content={formatDateTime(newest.timestamp)}>
            <time dateTime={newest.timestamp} tabIndex={0}>
              {moved}
            </time>
          </Tooltip>
        )}
      </div>
      {strip}
      <div className="plan-overview-progress-line">
        {words.map(
          ({ count, label, status }) =>
            count > 0 && (
              <span className="plan-overview-progress-word" key={status}>
                <span
                  className="plan-overview-swatch"
                  data-status={status}
                  aria-hidden="true"
                />
                {count} {label}
              </span>
            ),
        )}
      </div>
    </>
  );
}
