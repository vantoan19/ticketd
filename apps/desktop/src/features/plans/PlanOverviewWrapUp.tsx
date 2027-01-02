import { useId, useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  Alert,
  AlertActions,
  AlertDescription,
  AlertTitle,
} from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { useStatusLine } from "@/components/ui/use-status-line";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { TicketPropertyChoices } from "@/features/tickets/TicketCommandPicker";
import { client, type Ticket } from "@/lib/api/client";
import { describeFailure } from "@/lib/api/describe-failure";
import type { Plan, View } from "@/lib/api/plans";
import { plural } from "@/lib/format";
import { planAssignmentChoices } from "./plan-assignment";
import { usePlanArchive, type PlanViewState } from "./usePlanView";
import { planReviewRead } from "./review/reads";
import { useRead } from "@/lib/workspace-reads";
import "./plan-overview-panels.css";

export function PlanOverviewWrapUp({
  view,
  plans,
  state,
}: {
  view: View;
  plans: readonly Plan[];
  state: PlanViewState;
}) {
  const titleId = useId();
  const {
    archive,
    pending: archiving,
    dialog,
  } = usePlanArchive(view.plan, state);
  const review = useRead(planReviewRead, view.plan.id).value;
  // A Plan reviewed once asks for its report and your answer before anything else.
  // So does one whose work changed since, or with a change you asked for.
  const waiting = Boolean(
    review &&
    (review.changed ||
      review.request ||
      (!review.accepted &&
        (review.report?.current ||
          (review.once && review.open.length === 0 && review.done > 0)))),
  );
  const remaining = view.work?.wrap_up;
  if (!remaining || waiting) return null;

  const first = remaining[0];
  let description =
    view.counts.canceled > 0 || view.counts.duplicate > 0
      ? "No open tickets remain."
      : "Every ticket is done.";
  if (first)
    description =
      remaining.length === 1
        ? `Only ${first} is left, blocked by another Plan.`
        : `${remaining.length} tickets are left, blocked by other Plans.`;

  return (
    <div className="plan-overview-callout plan-overview-wrap-up">
      <Alert presentation="callout" role="region" aria-labelledby={titleId}>
        <div className="plan-overview-wrap-up-copy">
          <AlertTitle id={titleId} level={2}>
            Ready to wrap up
          </AlertTitle>
          <AlertDescription>{description}</AlertDescription>
        </div>
        <AlertActions>
          {first && (
            <MoveRemainingTickets
              current={view.plan}
              plans={plans}
              state={state}
              references={remaining}
              subject={
                remaining.length === 1
                  ? first
                  : plural(remaining.length, "ticket")
              }
            />
          )}
          <Button
            size="sm"
            disabled={state.pending || archiving}
            onClick={archive}
          >
            Archive Plan
          </Button>
        </AlertActions>
      </Alert>
      {dialog}
    </div>
  );
}

function MoveRemainingTickets({
  current,
  plans,
  state,
  references,
  subject,
}: {
  current: Plan;
  plans: readonly Plan[];
  state: PlanViewState;
  references: string[];
  subject: string;
}) {
  const [open, setOpen] = useState(false);
  const statusLine = useStatusLine();

  function move(destination: string) {
    setOpen(false);
    if (destination === current.id || state.pending) return;

    const name = plans.find((plan) => plan.id === destination)?.name;
    const destinationId = destination || null;
    const moveTickets = batchMove(references, current.id, destinationId);

    async function finishMove() {
      await state.apply(moveTickets.write);
      const confirmed = moveTickets.confirmed;
      const restore = confirmed.length
        ? batchMove(
            confirmed.map((ticket) => ticket.reference),
            destinationId,
            current.id,
            true,
          )
        : null;
      const undo = restore
        ? async function undoMove() {
            await state.apply(restore.write);
            const problem = restore.failure();
            const skipped = restore.skipped;
            if (skipped.length === 0) {
              if (problem) throw problem.reason;
              return;
            }

            const failure =
              problem && describeFailure(problem.reason, "undo the move");
            const skippedMessage =
              skipped.length === 1
                ? `${skipped[0]} changed elsewhere.`
                : `${plural(skipped.length, "ticket")} changed elsewhere.`;
            statusLine.show({
              tone: "error",
              message: [
                "Couldn't undo the move for every ticket.",
                skippedMessage,
                failure?.sentence,
              ]
                .filter(Boolean)
                .join(" "),
              details: [
                `Skipped tickets: ${skipped.join(", ")}`,
                failure?.details,
              ]
                .filter(Boolean)
                .join("\n"),
              ...(failure?.action === "retry" && {
                action: { label: "Retry", run: undoMove },
              }),
            });
          }
        : undefined;
      const problem = moveTickets.failure();
      if (!problem) {
        statusLine.show({
          message: name
            ? `Moved ${subject} to ${name}`
            : `Removed ${subject} from ${current.name}`,
          ...(undo && { undo }),
        });
        return;
      }

      const failure = describeFailure(problem.reason, `move ${subject}`);
      const retry = failure.action === "retry";
      const unconfirmed =
        failure.code === "conflict"
          ? "A remaining ticket's Plan changed elsewhere."
          : "Couldn't confirm the rest.";
      statusLine.show({
        tone: "error",
        message: confirmed.length
          ? `Confirmed ${confirmed.length} of ${references.length} tickets moved. ${unconfirmed}`
          : `${failure.title}. ${failure.sentence}`,
        details: failure.details,
        ...(retry && { action: { label: "Retry", run: finishMove } }),
        ...(undo &&
          (retry
            ? { secondaryAction: { label: "Undo", run: undo } }
            : { undo })),
      });
    }

    void finishMove();
  }

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button variant="outline" size="sm" disabled={state.pending}>
          <DesktopIcon
            name="ArrowRightLeft"
            size={14}
            data-icon="inline-start"
          />
          Move {subject}…
        </Button>
      </PopoverTrigger>
      <PopoverContent
        variant="constrained-list"
        align="start"
        data-choices=""
        aria-label="Plan choices"
      >
        <TicketPropertyChoices
          scope="Plan"
          options={planAssignmentChoices(plans, current.id)}
          selected={current.id}
          disabled={state.pending}
          onSelect={move}
        />
      </PopoverContent>
    </Popover>
  );
}

// The core accepts at most 100 edits per batch. Retry skips acknowledged
// batches and reuses the ID when a write's reply may have been lost.
function batchMove(
  references: string[],
  fromPlanId: string | null,
  toPlanId: string | null,
  skipConflicts = false,
) {
  const pending: { references: string[]; requestId: string }[] = [];
  const batchSize = 100;
  for (let start = 0; start < references.length; start += batchSize) {
    pending.push({
      references: references.slice(start, start + batchSize),
      requestId: crypto.randomUUID(),
    });
  }
  const confirmed: Ticket[] = [];
  const skipped: string[] = [];
  let problem: { reason: unknown } | null = null;

  return {
    confirmed,
    skipped,
    failure: () => problem,
    async write() {
      const from = confirmed.length;
      problem = null;
      try {
        for (let batch = pending[0]; batch; batch = pending[0]) {
          const result = await client.movePlanTickets(
            batch.references,
            fromPlanId,
            toPlanId,
            skipConflicts,
            batch.requestId,
          );
          confirmed.push(...result.tickets);
          skipped.push(...result.skipped);
          pending.shift();
        }
      } catch (reason) {
        problem = { reason };
      }
      // Report acknowledged writes even while the remaining batch awaits Retry.
      return confirmed.slice(from);
    },
  };
}
