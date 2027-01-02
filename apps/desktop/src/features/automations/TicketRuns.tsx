import { useContext, useRef, useState } from "react";
import { ArrowUpRight, RotateCw } from "@/lib/icons";
import {
  Alert,
  AlertActions,
  AlertDescription,
  AlertTitle,
} from "@/components/ui/alert";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { Button } from "@/components/ui/button";
import {
  automationsClient,
  type TicketRun,
  type AutomationConnectorEffect,
} from "@/features/automations/client";
import { RunAgainReview } from "@/features/automations/RunAgainReview";
import { RunNavigation } from "@/features/automations/navigation";
import { RunMark } from "@/features/automations/RunsList";
import { runStatusText } from "@/features/automations/runs-model";
import { chatTime } from "@/features/chats/model";
import type { useTicketRuns } from "@/features/automations/use-ticket-runs";
import { RailSection } from "@/features/tickets/RailSection";
import "@/features/automations/automations.css";

const nameOf = (run: TicketRun) =>
  run.automation_name.trim() || "An Automation";

/** Notices shown before the rest fold into one line. */
const SHOWN = 2;

/**
 * A notice at the top of a ticket for each of its runs that needs attention,
 * newest first, each with when it started. It stays until the person runs the
 * run again, takes it over or dismisses it; opening the run leaves it.
 */
export function RunNotices({
  runs,
  error,
  reload,
  primary = true,
  visibleCount,
}: ReturnType<typeof useTicketRuns> & {
  primary?: boolean;
  visibleCount?: number;
}) {
  const openRun = useContext(RunNavigation);
  const [failure, setFailure] = useState<{
    description: FailureDescription;
    retry?: () => void;
  } | null>(null);
  const [busy, setBusy] = useState(false);
  const [review, setReview] = useState<{
    id: string;
    requestId: string;
    effects: AutomationConnectorEffect[];
  } | null>(null);
  const reviewedRun = runs.find((run) => run.id === review?.id);
  const runAgainButton = useRef<HTMLButtonElement | null>(null);
  const [checking, setChecking] = useState(false);
  const [needsCheck, setNeedsCheck] = useState(false);
  const [all, setAll] = useState(false);
  const waiting = runs.filter((run) => run.needs_you);
  const folded = all ? 0 : Math.max(0, waiting.length - SHOWN);
  const visibleWaiting =
    visibleCount === undefined
      ? waiting.slice(0, waiting.length - folded)
      : waiting.slice(0, visibleCount);
  const act = (
    action: () => Promise<unknown>,
    verb: string,
    retryable = true,
  ) => {
    setBusy(true);
    void (async () => {
      try {
        await action();
        setFailure(null);
      } catch (reason) {
        if (!retryable) setNeedsCheck(true);
        setFailure({
          description: describeFailure(reason, verb),
          ...(retryable && { retry: () => act(action, verb) }),
        });
      }
      // Run again queues a new identity. Keep its old button locked while a
      // read establishes whether the earlier request already queued that run.
      const known = await reload();
      if (known && !retryable) setNeedsCheck(false);
      setBusy(false);
    })();
  };
  const runAgain = (
    id: string,
    requestId: string,
    reviewed?: AutomationConnectorEffect[],
  ) =>
    act(
      async () => {
        const result = await automationsClient.runAgain(
          id,
          requestId,
          reviewed,
        );
        setReview(
          "connector_effects" in result
            ? { id, requestId, effects: result.connector_effects }
            : null,
        );
      },
      "run this Automation again",
      false,
    );
  const checkRuns = async () => {
    setChecking(true);
    if (await reload()) {
      setNeedsCheck(false);
      setFailure(null);
    }
    setChecking(false);
  };

  return (
    <>
      {visibleWaiting.map((run, index) => {
        const isPrimary = primary && index === 0;
        return (
          <Alert
            key={run.id}
            tone="attention"
            role="region"
            aria-label={`${nameOf(run)} needs attention`}
            className="mb-6"
          >
            <div data-ticket-notice-message className="run-notice-message">
              <AlertTitle>
                {nameOf(run)} needs attention · {chatTime(run.created_at)}
              </AlertTitle>
              {(run.reason || run.automation_deleted) && (
                <AlertDescription>
                  {[
                    run.reason,
                    run.automation_deleted && "Its Automation was deleted.",
                  ]
                    .filter(Boolean)
                    .join(" ")}
                </AlertDescription>
              )}
            </div>
            <AlertActions
              leading={
                <Button
                  variant="ghost"
                  size="compact"
                  disabled={busy}
                  onClick={() =>
                    act(
                      () => automationsClient.dismissRun(run.id),
                      "dismiss this run",
                    )
                  }
                >
                  Dismiss
                </Button>
              }
              trailing={
                <>
                  <Button
                    variant={!again(run) && isPrimary ? "default" : "paper"}
                    size="compact"
                    onClick={() => openRun?.(run.id)}
                  >
                    <ArrowUpRight aria-hidden="true" />
                    Open run
                  </Button>
                  {again(run) && (
                    <Button
                      variant={isPrimary ? "default" : "paper"}
                      size="compact"
                      disabled={busy || needsCheck}
                      onClick={(event) => {
                        runAgainButton.current = event.currentTarget;
                        runAgain(run.id, crypto.randomUUID());
                      }}
                    >
                      <RotateCw aria-hidden="true" />
                      Run again
                    </Button>
                  )}
                </>
              }
            />
          </Alert>
        );
      })}
      <RunAgainReview
        automationName={reviewedRun && nameOf(reviewedRun)}
        effects={review?.effects ?? null}
        busy={busy}
        onClose={() => setReview(null)}
        onRunAgain={() =>
          review && runAgain(review.id, review.requestId, review.effects)
        }
        returnFocus={runAgainButton}
        failure={failure?.description ?? null}
      />
      {visibleCount === undefined && folded > 0 && (
        <Button
          variant="ghost"
          size="sm"
          className="mb-6"
          onClick={() => setAll(true)}
        >
          {folded === 1
            ? "Show 1 more run that needs attention"
            : `Show ${folded} more runs that need attention`}
        </Button>
      )}
      {failure && !review && (
        <FailureAlert
          failure={failure.description}
          {...(failure.retry && { onRetry: failure.retry })}
          className="mb-6"
        />
      )}
      {error && <FailureAlert failure={error} className="mb-6" />}
      {(needsCheck || error) && (
        <Button
          variant="paper"
          size="sm"
          disabled={busy || checking}
          onClick={() => void checkRuns()}
        >
          {checking ? "Checking saved runs…" : "Check saved runs"}
        </Button>
      )}
    </>
  );
}

/** A step's start is made again from its card on the ticket, not from here. */
function again(run: TicketRun) {
  return run.automation_id !== "" && !run.automation_deleted;
}

/**
 * The "Runs" section of a ticket's side panel, shown when it has runs.
 */
export function TicketRunsSection({ runs }: { runs: TicketRun[] }) {
  const openRun = useContext(RunNavigation);
  if (runs.length === 0) return null;
  return (
    <RailSection label="Runs" count={runs.length}>
      <ul className="ticket-runs">
        {runs.map((run) => (
          <li key={run.id}>
            <button
              type="button"
              className="ticket-run"
              data-run-state={run.needs_you ? "needs_attention" : run.status}
              onClick={() => openRun?.(run.id)}
            >
              <span className="ticket-run-mark">
                <RunMark run={run} size={15} dot={8} />
              </span>
              <span className="ticket-run-name">{nameOf(run)}</span>
              <span className="ticket-run-state">{runStatusText(run)}</span>
              <time dateTime={run.created_at}>{chatTime(run.created_at)}</time>
            </button>
          </li>
        ))}
      </ul>
    </RailSection>
  );
}
