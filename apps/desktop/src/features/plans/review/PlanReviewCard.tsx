import { useId, type KeyboardEvent, type ReactNode } from "react";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Time } from "@/components/ui/time";
import { useStatusLine } from "@/components/ui/use-status-line";
import { MarkdownDocument } from "@/features/markdown/MarkdownDocument";
import type { PlanReview } from "@/lib/api/plan-reviews";
import { ariaKeyShortcuts, shortcutLabel } from "@/lib/shortcuts";
import { useRead } from "@/lib/workspace-reads";
import { planReviewRead } from "./reads";
import { useReviewChange } from "./use-review-change";
import { closedBy, listed } from "./words";
import "./plan-review.css";

/** Where a Plan reviewed once stands: its report, or your answer to it. */
export function PlanReviewCard({ planId }: { planId: string }) {
  const review = useRead(planReviewRead, planId).value;
  if (!review) return null;
  return <ReviewState key={planId} review={review} />;
}

function ReviewState({ review }: { review: PlanReview }) {
  const { change, busy, failure } = useReviewChange(review.plan_id);
  const statusLine = useStatusLine();
  const { report, accepted } = review;
  const alert = failure && <FailureAlert failure={failure} size="compact" />;

  if (accepted) {
    const since = review.changed;
    const opened = since?.opened ?? [];
    return (
      <Card
        title="Accepted"
        meta={
          <>
            <Time value={accepted.accepted_at} /> · by you
          </>
        }
      >
        <p>
          You accepted what {report?.agent ?? "the Agent"} reported. Merging the
          work and archiving the Plan stay your decisions.
        </p>
        {since && (
          <p className="plan-review-note">
            Since then:{" "}
            {[
              opened.length > 0 && `${listed(opened)} opened`,
              since.newer_work && "newer work was linked",
            ]
              .filter(Boolean)
              .join(" and ")}
            .
          </p>
        )}
        {report && (
          <details className="plan-review-report">
            <summary>What you accepted</summary>
            <MarkdownDocument source={report.brief} />
          </details>
        )}
      </Card>
    );
  }

  if (!review.once) return null;
  const ready = review.open.length === 0 && review.done > 0;

  if (!report) {
    if (!ready) return null;
    return (
      <Card title="No report yet">
        <p>
          Every ticket is done. This version of ticketd cannot start the report.
        </p>
        <div className="plan-review-actions">
          <Button
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={() =>
              void change(
                { kind: "choose", once: false, agent: review.agent },
                "go back to reviewing ticket by ticket",
              )
            }
          >
            Review ticket by ticket
          </Button>
        </div>
        {alert}
      </Card>
    );
  }

  const byline = (
    <>
      {report.agent ?? "Agent"} · <Time value={report.written_at} />
    </>
  );

  if (!report.current) {
    return (
      <Card title="The report is out of date" meta={byline}>
        <p>
          It saw {listed(report.tickets.map(({ reference }) => reference))}. The
          Plan changed since, so it can no longer be accepted.
        </p>
        <details className="plan-review-report">
          <summary>Read it anyway</summary>
          <MarkdownDocument source={report.brief} />
        </details>
      </Card>
    );
  }

  async function accept(reportId: string) {
    if (busy) return;
    const answered = await change(
      { kind: "accept", report: reportId },
      "accept the result",
    );
    const fact = answered?.accepted?.id;
    if (!fact) return;
    statusLine.show({
      message: "Accepted the result",
      undo: async () => {
        await change({ kind: "undo", fact }, "undo accepting the result");
      },
    });
  }

  function shortcut(event: KeyboardEvent) {
    if (event.key !== "Enter" || !(event.metaKey || event.ctrlKey)) return;
    event.preventDefault();
    void accept(report!.id);
  }

  const closed = closedBy(report.tickets);
  return (
    <Card
      title="Ready for review"
      meta={byline}
      onKeyDown={shortcut}
      footer={
        <>
          <p className="plan-review-note">
            Accepting records your yes. Merging and archiving stay your
            decisions.
          </p>
          <div className="plan-review-actions">
            <Button
              size="sm"
              disabled={busy}
              aria-keyshortcuts={ariaKeyShortcuts("dialog-submit-form")}
              onClick={() => void accept(report.id)}
            >
              Accept the result
              <ButtonKeyHint>
                {shortcutLabel("dialog-submit-form")}
              </ButtonKeyHint>
            </Button>
          </div>
          {alert}
        </>
      }
    >
      <MarkdownDocument source={report.brief} />
      {closed.map((line) => (
        <p className="plan-review-note" key={line}>
          {line}
        </p>
      ))}
    </Card>
  );
}

function Card({
  title,
  meta,
  onKeyDown,
  footer,
  children,
}: {
  title: string;
  meta?: ReactNode;
  footer?: ReactNode;
  onKeyDown?: (event: KeyboardEvent) => void;
  children: ReactNode;
}) {
  const titleId = useId();
  return (
    <section
      className="plan-review"
      aria-labelledby={titleId}
      onKeyDown={onKeyDown}
    >
      <div className="plan-review-body">
        <header className="plan-review-head">
          {meta && <p className="plan-review-byline">{meta}</p>}
          <h2 className="plan-review-title" id={titleId}>
            {title}
          </h2>
        </header>
        {children}
      </div>
      {footer && <div className="plan-review-footer">{footer}</div>}
    </section>
  );
}
