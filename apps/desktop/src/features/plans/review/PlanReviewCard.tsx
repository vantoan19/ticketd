import {
  useContext,
  useId,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import { Card as KitCard } from "@/components/ui/card";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import { StatusDot } from "@/components/ui/status-dot";
import { Time } from "@/components/ui/time";
import { useStatusLine } from "@/components/ui/use-status-line";
import { AgentFace } from "@/features/agents/AgentFace";
import { agentsRead } from "@/features/agents/reads";
import { DocumentNavigation } from "@/features/documents/navigation";
import { MarkdownDocument } from "@/features/markdown/MarkdownDocument";
import {
  planReviewsClient,
  type PlanChangeTarget,
  type PlanReport,
  type PlanReview,
} from "@/lib/api/plan-reviews";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  ariaKeyShortcuts,
  matchesShortcut,
  shortcutLabel,
} from "@/lib/shortcuts";
import { useRead, useWrote } from "@/lib/workspace-reads";
import { AskForChange, type Member } from "./AskForChange";
import { planReviewRead } from "./reads";
import { useReviewChange } from "./use-review-change";
import { closedBy, headline, listed } from "./words";
import "./plan-review.css";

type Places = {
  members: readonly Member[];
  spec: { id: string; heading: string } | null;
  onOpen: (reference: string) => void;
};

/** Where a Plan reviewed once stands: its report, or your answer to it. */
export function PlanReviewCard({
  planId,
  ...places
}: { planId: string } & Places) {
  const review = useRead(planReviewRead, planId).value;
  // Nothing to show, and so nothing more to read, for a Plan reviewed ticket by ticket.
  if (!review || (!review.once && !review.accepted)) return null;
  return <ReviewState key={planId} review={review} {...places} />;
}

function ReviewState({
  review,
  members,
  spec,
  onOpen,
}: { review: PlanReview } & Places) {
  const { change, busy, failure } = useReviewChange(review.plan_id);
  const statusLine = useStatusLine();
  const agents = useRead(agentsRead, null).value;
  const [asking, setAsking] = useState(false);
  const { report, accepted, request } = review;
  const alert = failure && <FailureAlert failure={failure} size="compact" />;
  const chosen = agents?.find((agent) => agent.id === review.agent);

  if (accepted) {
    const since = review.changed;
    const opened = since?.opened ?? [];
    return (
      <Card
        title={since ? "Changed after you accepted" : "Accepted"}
        meta={
          <>
            Accepted · <Time value={accepted.accepted_at} /> · by you
          </>
        }
      >
        <p>
          {since
            ? opened.length > 0
              ? `You get a new review when ${listed(opened)} ${opened.length > 1 ? "are" : "is"} done. Your decision stays.`
              : "Newer work was linked since. Your decision stays."
            : `You accepted what ${report?.agent ?? "the Agent"} reported. Merging the work and archiving the Plan stay your decisions.`}
        </p>
        {report && (
          <details className="plan-review-report">
            <summary>What you accepted</summary>
            <MarkdownDocument source={report.brief} />
          </details>
        )}
        <OpenButtons references={opened} onOpen={onOpen} />
        {since && (
          <ReportStart review={review} agent={chosen?.name} onError={alert} />
        )}
      </Card>
    );
  }

  if (request) {
    return (
      <Card
        title="Change requested"
        meta={
          <>
            <Time value={request.asked_at} /> · by you
          </>
        }
      >
        <p>{request.words}</p>
        <p className="plan-review-note">
          {chosen?.name ?? "The Agent"} reports again when {request.reference}{" "}
          is done.
        </p>
        <OpenButtons references={[request.reference]} onOpen={onOpen} />
        <ReportStart review={review} agent={chosen?.name} onError={alert} />
      </Card>
    );
  }

  const ready = review.open.length === 0 && review.done > 0;

  if (!report) {
    if (!ready) return null;
    return (
      <Card title="No report yet">
        <p>Every ticket is done.</p>
        <ReportStart review={review} agent={chosen?.name} onError={alert} />
        <div className="plan-review-actions">
          <Button
            variant="ghost"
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

  const author = agents?.find((agent) => agent.name === report.agent);
  const byline = (
    <>
      {author && <AgentFace agent={author} size={18} />}
      <strong>{report.agent ?? "Agent"}</strong> ·{" "}
      <Time value={report.written_at} />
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
        <ReportStart review={review} agent={chosen?.name} onError={alert} />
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

  async function ask(
    reportId: string,
    words: string,
    target: PlanChangeTarget,
  ) {
    const answered = await change(
      { kind: "ask", report: reportId, words, target },
      "ask for a change",
    );
    const sent = answered?.request;
    if (!sent) return;
    setAsking(false);
    statusLine.show({
      message: `Asked for a change in ${sent.reference}`,
      undo: async () => {
        await change({ kind: "undo", fact: sent.id }, "undo your request");
      },
    });
  }

  function shortcut(event: KeyboardEvent) {
    if (asking) return;
    if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      void accept(report!.id);
    } else if (matchesShortcut(event, "ticket-review-send-back")) {
      event.preventDefault();
      setAsking(true);
    }
  }

  return (
    <Card
      title="Ready for review"
      meta={byline}
      onKeyDown={shortcut}
      footer={
        asking ? (
          <>
            <AskForChange
              planId={review.plan_id}
              members={members}
              busy={busy}
              onSend={(words, target) => void ask(report.id, words, target)}
              onCancel={() => setAsking(false)}
            />
            {alert}
          </>
        ) : (
          <>
            <p className="plan-review-note">
              Accepting records your yes. Merging and archiving stay your
              decisions.
            </p>
            <div className="plan-review-actions">
              <Button
                variant="ghost"
                size="sm"
                aria-keyshortcuts={ariaKeyShortcuts("ticket-review-send-back")}
                onClick={() => setAsking(true)}
              >
                <DesktopIcon name="RotateCcw" size={14} />
                Ask for a change
                <ButtonKeyHint>
                  {shortcutLabel("ticket-review-send-back")}
                </ButtonKeyHint>
              </Button>
              <Button
                size="sm"
                disabled={busy}
                aria-keyshortcuts={ariaKeyShortcuts("dialog-submit-form")}
                onClick={() => void accept(report.id)}
              >
                <DesktopIcon name="Check" size={14} />
                Accept the result
                <ButtonKeyHint>
                  {shortcutLabel("dialog-submit-form")}
                </ButtonKeyHint>
              </Button>
            </div>
            {alert}
          </>
        )
      }
    >
      <ReportBody report={report} spec={spec} onOpen={onOpen} />
    </Card>
  );
}

const MET = {
  met: { icon: "Check", word: "Met" },
  failed: { icon: "X", word: "Failed" },
  not_tried: { icon: "CircleDashed", word: "Not tried" },
} as const;

function ReportBody({
  report,
  spec,
  onOpen,
}: {
  report: PlanReport;
  spec: { id: string; heading: string } | null;
  onOpen: (reference: string) => void;
}) {
  const openDocument = useContext(DocumentNavigation);
  const { lead, rest } = headline(report.brief);
  return (
    <>
      <p className="plan-review-lead">{lead}</p>
      {rest && <MarkdownDocument source={rest} />}
      {report.asked && (
        <div className="plan-review-asked">
          <p className="plan-review-note">You asked for</p>
          <p>{report.asked.words}</p>
          <OpenButtons references={[report.asked.reference]} onOpen={onOpen} />
        </div>
      )}
      {report.points.length > 0 && (
        <>
          <p className="plan-review-note">
            Asked for in{" "}
            {spec ? (
              <Button
                variant="link"
                size="inline"
                onClick={() => openDocument?.(spec.id, "Back to the Plan")}
              >
                {spec.heading}
              </Button>
            ) : (
              "the Plan’s purpose"
            )}
          </p>
          <ul className="plan-review-points">
            {report.points.map((point, place) => (
              <li key={`${place} ${point.asked}`} data-met={point.met}>
                <DesktopIcon name={MET[point.met].icon} size={14} />
                <span className="sr-only">{MET[point.met].word}:</span>
                <span className="plan-review-point">{point.asked}</span>
                {point.ticket ? (
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => onOpen(point.ticket!)}
                  >
                    {point.proof || point.ticket}
                    <DesktopIcon name="ChevronRight" size={14} />
                  </Button>
                ) : (
                  <span className="plan-review-note">{point.proof}</span>
                )}
              </li>
            ))}
          </ul>
        </>
      )}
      {report.not_tried.map((line) => (
        <p className="plan-review-untried" key={line}>
          <StatusDot tone="attention" />
          Not tried {line}
        </p>
      ))}
      {closedBy(report.tickets).map((line) => (
        <p className="plan-review-note" key={line}>
          {line}
        </p>
      ))}
    </>
  );
}

function OpenButtons({
  references,
  onOpen,
}: {
  references: readonly string[];
  onOpen: (reference: string) => void;
}) {
  if (references.length === 0) return null;
  return (
    <div className="plan-review-open">
      {references.map((reference) => (
        <Button
          key={reference}
          variant="outline"
          size="sm"
          onClick={() => onOpen(reference)}
        >
          Open {reference}
        </Button>
      ))}
    </div>
  );
}

/** The report's Agent: start it, see it work, or why it stopped. */
function ReportStart({
  review,
  agent,
  onError,
}: {
  review: PlanReview;
  agent: string | undefined;
  onError: ReactNode;
}) {
  const wrote = useWrote();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<ReturnType<
    typeof describeFailure
  > | null>(null);
  const { writing } = review;
  const who = agent ?? "the Agent";

  async function run(action: () => Promise<unknown>, words: string) {
    setBusy(true);
    setFailure(null);
    try {
      await action();
      void wrote();
    } catch (reason) {
      setFailure(describeFailure(reason, words));
    } finally {
      setBusy(false);
    }
  }

  if (writing && !writing.stopped) {
    return (
      <div className="plan-review-writing">
        <p className="plan-review-note">{who} is writing the report.</p>
        <Button
          variant="outline"
          size="sm"
          disabled={busy}
          onClick={() =>
            void run(async () => {
              const { automationsClient } =
                await import("@/features/automations/client");
              await automationsClient.stopRun(writing.run);
            }, "stop the report")
          }
        >
          Stop
        </Button>
      </div>
    );
  }
  if (review.open.length > 0 || review.done === 0 || !review.once) return null;
  return (
    <>
      {writing?.stopped && <p>{writing.stopped}</p>}
      {agent && !review.starts_here && (
        <p className="plan-review-note">
          {agent} is switched off on this computer.
        </p>
      )}
      <div className="plan-review-actions">
        <Button
          size="sm"
          disabled={busy || !review.agent}
          onClick={() =>
            void run(
              () => planReviewsClient.startReport(review.plan_id),
              "start the report",
            )
          }
        >
          Start {who}’s report
        </Button>
      </div>
      {failure && <FailureAlert failure={failure} size="compact" />}
      {onError}
    </>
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
    <KitCard asChild variant="summary">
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
    </KitCard>
  );
}
