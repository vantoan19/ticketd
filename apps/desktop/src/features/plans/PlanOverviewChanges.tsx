import { useId } from "react";
import { ListPlus, MessagesSquare } from "lucide-react";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Reference } from "@/components/ui/reference";
import { Time } from "@/components/ui/time";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { plansClient, type Plan, type PlanActivity } from "@/lib/api/plans";
import { firstSentence } from "@/lib/plain-text";
import { usePreferences } from "@/lib/preferences";
import { read, skip, useRead } from "@/lib/workspace-reads";
import "./plan-overview-work.css";

const planActivityRead = read({
  key: "plan-activity",
  call: (id: string) => plansClient.activity(id, 5),
  failure: "load recent Plan changes",
});

export function PlanOverviewChanges({
  plan,
  selected,
  onOpen,
}: {
  plan: Plan;
  selected: string | null;
  onOpen: (reference: string, trigger: HTMLElement) => void;
}) {
  const { planLastLook } = usePreferences();
  const since = Date.parse(planLastLook[plan.id] ?? "");
  const show = !plan.archived && Number.isFinite(since);
  const { value, failure, retry } = useRead(
    planActivityRead,
    show ? plan.id : skip,
  );
  const heading = useId();
  const changes = value?.filter((event) => Date.parse(event.timestamp) > since);
  if (!show || (!changes?.length && !failure)) return null;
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
          {changes.map((event) => (
            <li
              key={event.reference}
              className="plan-overview-ticket-row"
              data-selected={selected === event.reference ? "" : undefined}
            >
              <button
                type="button"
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
          ))}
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
