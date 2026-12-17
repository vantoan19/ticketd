import { useId, useLayoutEffect } from "react";
import { ListPlus, MessagesSquare } from "lucide-react";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Reference } from "@/components/ui/reference";
import { Time } from "@/components/ui/time";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import type { PlanChoice } from "@/features/tickets/ticket-actions-support";
import type { Project } from "@/lib/api/client";
import {
  plansClient,
  type Plan,
  type PlanActivity,
  type View,
} from "@/lib/api/plans";
import { firstSentence } from "@/lib/plain-text";
import { usePreferences } from "@/lib/preferences";
import { read, skip, useRead, useVisible } from "@/lib/workspace-reads";
import type { ReportPlanActivity } from "./plan-last-look";
import { PlanTicketMenu } from "./PlanTicketMenu";
import "./plan-overview-work.css";

const planActivityRead = read({
  key: "plan-activity",
  call: (id: string) => plansClient.activity(id, 5),
  failure: "load recent Plan changes",
});

// A successful empty first read establishes a visit without marking any activity read.
const emptyLastLook = Date.parse("0000-01-01T00:00:00.000Z");

export function PlanOverviewChanges({
  plan,
  members,
  projects,
  plans,
  selected,
  onOpen,
  onSeen,
}: {
  plan: Plan;
  members: View["members"];
  projects: readonly Project[];
  plans: readonly PlanChoice[];
  selected: string | null;
  onOpen: (reference: string, trigger?: HTMLElement) => void;
  onSeen: ReportPlanActivity;
}) {
  const { planLastLook } = usePreferences();
  const since = Date.parse(planLastLook[plan.id] ?? "");
  const firstVisit = !Number.isFinite(since);
  const visible = useVisible();
  const { value, failure, retry } = useRead(
    planActivityRead,
    plan.archived ? skip : plan.id,
  );
  const heading = useId();
  const changes = value?.filter((event) => Date.parse(event.timestamp) > since);
  const cutoff = (firstVisit ? value : changes)?.reduce(
    (latest, event) => Math.max(latest, Date.parse(event.timestamp)),
    firstVisit ? emptyLastLook : -Infinity,
  );
  useLayoutEffect(() => {
    if (visible && !failure && cutoff !== undefined && Number.isFinite(cutoff))
      onSeen(plan.id, cutoff, firstVisit);
  }, [cutoff, failure, firstVisit, onSeen, plan.id, visible]);
  if (!changes?.length && !failure) return null;
  return (
    <section aria-labelledby={heading}>
      <h2 className="plan-overview-section-heading" id={heading}>
        Since you last looked
      </h2>
      {failure && (
        <FailureAlert size="compact" failure={failure} onRetry={retry} />
      )}
      {!!changes?.length && (
        <ul
          className="plan-overview-changes plan-overview-ticket-rows"
          role="list"
        >
          {changes.map((event) => {
            const member = members.find(
              (candidate) => candidate.reference === event.reference,
            );
            const row = (
              <li
                key={event.reference}
                className="plan-overview-ticket-row"
                data-selected={selected === event.reference ? "" : undefined}
              >
                <button
                  type="button"
                  data-overview-reference={event.reference}
                  className="plan-overview-ticket-row-button"
                  aria-current={selected === event.reference || undefined}
                  onClick={(click) =>
                    onOpen(event.reference, click.currentTarget)
                  }
                >
                  <ChangeIcon event={event} />
                  <Reference>{event.reference}</Reference>{" "}
                  <ChangeText event={event} />
                </button>
                <span className="plan-overview-row-time">
                  <Time value={event.timestamp} format="compact" />
                </span>
              </li>
            );
            // A ticket that has left the Plan keeps the plain row.
            return member ? (
              <PlanTicketMenu
                key={event.reference}
                member={member}
                planId={plan.id}
                projects={projects}
                plans={plans}
                open={selected === event.reference}
                onOpen={() => onOpen(event.reference)}
              >
                {row}
              </PlanTicketMenu>
            ) : (
              row
            );
          })}
        </ul>
      )}
    </section>
  );
}

function ChangeIcon({ event }: { event: PlanActivity }) {
  if (event.kind === "status") {
    return (
      <StatusIcon
        status={event.to}
        size={14}
        className="plan-overview-row-status"
        decorative
      />
    );
  }
  const Icon = event.kind === "joined" ? ListPlus : MessagesSquare;
  return (
    <Icon
      size={14}
      className="plan-overview-row-status text-muted-foreground"
      aria-hidden="true"
    />
  );
}

function ChangeText({ event }: { event: PlanActivity }) {
  switch (event.kind) {
    case "status":
      return (
        <>
          <span className="plan-overview-row-title">{event.title}</span>{" "}
          <span className="plan-overview-row-meta">{event.to}</span>
        </>
      );
    case "joined":
      return (
        <span className="plan-overview-row-title">Joined · {event.title}</span>
      );
    case "update":
      return (
        <span className="plan-overview-row-title text-muted-foreground">
          {firstSentence(event.brief) || event.title}
        </span>
      );
  }
}
