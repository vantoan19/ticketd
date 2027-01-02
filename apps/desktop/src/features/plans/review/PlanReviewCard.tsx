import {
  useContext,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import { Card as KitCard, CardFooter } from "@/components/ui/card";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import { StatusDot } from "@/components/ui/status-dot";
import { Time } from "@/components/ui/time";
import { useStatusLine } from "@/components/ui/use-status-line";
import { AgentFace } from "@/features/agents/AgentFace";
import { agentsRead } from "@/features/agents/reads";
import { DocumentNavigation } from "@/features/documents/navigation";
import { MarkdownDocument } from "@/features/markdown/MarkdownDocument";
import { usePlanRecord } from "@/features/plans/record/use-plan-record";
import { useMainObjectAttachmentOpener } from "@/features/tabs/main-object-tabs-context";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { ReviewEvidence } from "@/features/tickets/TicketReviewProof";
import { attachments } from "@/lib/api/attachments";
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
import { useAskDraft } from "./ask-draft";
import { AskForChange, type Member } from "./AskForChange";
import { planReviewRead } from "./reads";
import { useReviewChange } from "./use-review-change";
import { closedBy, headline, listed } from "./words";
import "@/features/tickets/ticket-decision-card.css";
import "./plan-review.css";

type Places = {
  members: readonly Member[];
  spec: { id: string; heading: string } | null;
  onOpen: (reference: string) => void;
  /** Shows every piece of the Plan's evidence. */
  onEvidence?: () => void;
};

/** Where a Plan reviewed once stands: its report, or your answer to it. */
export function PlanReviewCard({
  planId,
  first,
  ...places
}: {
  planId: string;
  /** What came with the Plan: it stands until the review's own read answers. */
  first?: PlanReview | undefined;
} & Places) {
  const review = useRead(planReviewRead, planId).value ?? first;
  // Nothing to show, and so nothing more to read, for a Plan reviewed ticket by ticket.
  if (!review || (!review.once && !review.accepted)) return null;
  return <ReviewState key={planId} review={review} {...places} />;
}

function ReviewState({
  review,
  members,
  spec,
  onOpen,
  onEvidence,
}: { review: PlanReview } & Places) {
  const { change, busy, failure } = useReviewChange(review.plan_id);
  const statusLine = useStatusLine();
  const agents = useRead(agentsRead, null).value;
  const [opened, setAsking] = useState(false);
  const [draft, keepDraft] = useAskDraft(review.plan_id);
  // Words you left come back with their form, wherever the card moved.
  const asking = opened || draft !== null;
  const cancelAsking = () => {
    setAsking(false);
    keepDraft(null);
  };
  const { report, accepted, request } = review;
  const alert = failure && <FailureAlert failure={failure} size="compact" />;
  const chosen = agents?.find((agent) => agent.id === review.agent);
  const who = chosen?.name ?? "The Agent";

  if (accepted) {
    const since = review.changed;
    const opened = since?.opened ?? [];
    const title = since ? "Changed after you accepted" : "Accepted";
    return (
      <Card
        label={title}
        lip={
          <Disclosure
            brief={report?.brief}
            label="What you accepted"
            end={<OpenButtons references={opened} onOpen={onOpen} />}
          />
        }
      >
        <div className="ticket-decision-byline">
          <p className="ticket-decision-title">
            Accepted · <Time value={accepted.accepted_at} /> · by you
          </p>
          {since && (
            <span
              className="ticket-report-state ms-auto plan-review-changed"
              data-asks
            >
              <StatusDot tone="attention" />
              Changed after you accepted
            </span>
          )}
        </div>
        <p>
          {since
            ? opened.length > 0
              ? `You get a new review when ${listed(opened)} ${opened.length > 1 ? "are" : "is"} done. Your decision stays.`
              : "Newer work was linked since. Your decision stays."
            : `You accepted what ${report?.agent ?? "the Agent"} reported. Merging the work and archiving the Plan stay your decisions.`}
        </p>
        {since && (
          <ReportStart review={review} agent={chosen?.name} onError={alert} />
        )}
      </Card>
    );
  }

  if (request) {
    return (
      <Card
        label="Change requested"
        lip={
          <>
            <div className="ticket-decision-row plan-review-next">
              <span>
                {who} reports again when {request.reference} is done.
              </span>
              <OpenButtons references={[request.reference]} onOpen={onOpen} />
            </div>
            <ReportStart review={review} agent={chosen?.name} onError={alert} />
          </>
        }
      >
        <p className="ticket-decision-title">
          Change requested · <Time value={request.asked_at} /> · by you
        </p>
        <blockquote className="plan-review-words">{request.words}</blockquote>
      </Card>
    );
  }

  const ready = review.open.length === 0 && review.done > 0;

  if (!report) {
    if (!ready) return null;
    return (
      <Card label="No report yet">
        <p className="ticket-decision-title">No report yet</p>
        <p>Every ticket is done.</p>
        <ReportStart review={review} agent={chosen?.name} onError={alert} />
        <div className="plan-review-actions">
          <Button
            variant="ghost"
            size="compact"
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
  const byline = (state: ReactNode) => (
    <div className="ticket-decision-byline ticket-report-byline">
      {author && <AgentFace agent={author} size={18} />}
      <span className="font-medium text-foreground">
        {report.agent ?? "Agent"}
      </span>
      <Time value={report.written_at} />
      {state}
    </div>
  );

  if (!report.current) {
    return (
      <Card
        label="The report is out of date"
        lip={
          <>
            <Disclosure brief={report.brief} label="Read it anyway" />
            <ReportStart review={review} agent={chosen?.name} onError={alert} />
          </>
        }
      >
        {byline(
          <h2 className="ticket-report-state ms-auto">
            The report is out of date
          </h2>,
        )}
        <p>
          It saw {listed(report.tickets.map(({ reference }) => reference))}. The
          Plan changed since, so it can no longer be accepted.
        </p>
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
    cancelAsking();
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
      label="Ready for review"
      onKeyDown={shortcut}
      lip={
        asking ? (
          <>
            <AskForChange
              planId={review.plan_id}
              members={members}
              busy={busy}
              draft={draft}
              autoFocus={opened}
              onDraft={(next) => {
                setAsking(true);
                keepDraft(next);
              }}
              onSend={(words, target) => void ask(report.id, words, target)}
              onCancel={cancelAsking}
            />
            {alert}
          </>
        ) : (
          <>
            <p className="plan-review-means">
              Accepting records your yes. Merging and archiving stay your
              decisions.
            </p>
            <CardFooter
              trailing={
                <>
                  <Button
                    variant="ghost"
                    size="compact"
                    aria-keyshortcuts={ariaKeyShortcuts(
                      "ticket-review-send-back",
                    )}
                    onClick={() => setAsking(true)}
                  >
                    <DesktopIcon name="Undo2" size={14} />
                    Ask for a change
                    <ButtonKeyHint>
                      {shortcutLabel("ticket-review-send-back")}
                    </ButtonKeyHint>
                  </Button>
                  <Button
                    size="compact"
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
                </>
              }
            />
            {alert}
          </>
        )
      }
    >
      {byline(
        <h2 className="ticket-report-state ms-auto">
          <StatusIcon status="In review" size={14} decorative />
          Ready for review
        </h2>,
      )}
      <ReportBody
        planId={review.plan_id}
        report={report}
        spec={spec}
        onOpen={onOpen}
        onEvidence={onEvidence}
      />
    </Card>
  );
}

const MET = {
  met: { icon: "Check", word: "Met" },
  failed: { icon: "X", word: "Failed" },
  not_tried: { icon: "CircleDashed", word: "Not tried" },
} as const;

/** Puts every proof under its words once one of them no longer fits beside. */
function stackProofs(list: HTMLUListElement | null) {
  if (!list || typeof ResizeObserver === "undefined") return;
  let width = -1;
  const observer = new ResizeObserver(() => {
    if (list.clientWidth === width) return;
    width = list.clientWidth;
    delete list.dataset.stacked;
    const wrapped = [...list.children].some((row) => {
      const words = row.querySelector<HTMLElement>(".plan-review-point");
      const proof = row.lastElementChild as HTMLElement | null;
      if (!words || !proof || proof === words) return false;
      return proof.offsetTop > words.offsetTop + words.offsetHeight - 6;
    });
    if (wrapped) list.dataset.stacked = "";
  });
  observer.observe(list);
  return () => observer.disconnect();
}

function ReportBody({
  planId,
  report,
  spec,
  onOpen,
  onEvidence,
}: {
  planId: string;
  report: PlanReport;
  spec: { id: string; heading: string } | null;
  onOpen: (reference: string) => void;
  onEvidence: (() => void) | undefined;
}) {
  const openDocument = useContext(DocumentNavigation);
  const openAttachment = useMainObjectAttachmentOpener();
  const { record } = usePlanRecord(planId);
  const [failure, setFailure] = useState<ReturnType<
    typeof describeFailure
  > | null>(null);
  const { lead, rest } = headline(report.brief);
  const closed = closedBy(report.tickets).join(". ");

  /** The File that is the proof opens beside the report, compared. */
  async function openFile(id: string) {
    setFailure(null);
    try {
      openAttachment?.(await attachments.inspect(id), { compare: true });
    } catch (reason) {
      setFailure(describeFailure(reason, "open the file"));
    }
  }

  return (
    <>
      <div className="ticket-decision-report">
        <div className="ticket-report-lead">
          <MarkdownDocument source={lead} />
        </div>
        {rest && <MarkdownDocument source={rest} />}
      </div>
      {report.newer_work && (
        <p className="plan-review-note">
          Newer work was linked since {report.agent ?? "the Agent"} looked.
        </p>
      )}
      {report.asked && (
        <section className="plan-review-points">
          <h3>You asked for</h3>
          <ul>
            <li data-met="met">
              <DesktopIcon name="Check" size={14} />
              <span className="plan-review-point">{report.asked.words}</span>
              <ProofButton onClick={() => onOpen(report.asked!.reference)}>
                Done in {report.asked.reference}
              </ProofButton>
            </li>
          </ul>
        </section>
      )}
      {report.points.length > 0 && (
        <section className="plan-review-points">
          <h3>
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
          </h3>
          <ul ref={stackProofs}>
            {report.points.map((point, place) => (
              <li key={`${place} ${point.asked}`} data-met={point.met}>
                <DesktopIcon name={MET[point.met].icon} size={14} />
                <span className="sr-only">{MET[point.met].word}:</span>
                <span className="plan-review-point">{point.asked}</span>
                {point.file && openAttachment ? (
                  <ProofButton onClick={() => void openFile(point.file!)}>
                    {point.proof || "The file"}
                  </ProofButton>
                ) : point.ticket ? (
                  <ProofButton onClick={() => onOpen(point.ticket!)}>
                    {point.proof || point.ticket}
                  </ProofButton>
                ) : (
                  <span className="plan-review-note">{point.proof}</span>
                )}
              </li>
            ))}
          </ul>
        </section>
      )}
      {failure && <FailureAlert failure={failure} size="compact" />}
      {report.not_tried.length > 0 && (
        <div className="ticket-open-checks plan-review-untried">
          <ul>
            {report.not_tried.map((line) => (
              <li key={line}>
                <StatusDot tone="attention" />
                <span>Not tried {line}</span>
              </li>
            ))}
          </ul>
        </div>
      )}
      {(record?.evidence.total || closed) && (
        <div className="ticket-decision-row ticket-report-proof" data-review>
          {record?.evidence.total ? (
            <ReviewEvidence
              evidence={record.evidence}
              onEvidence={() => onEvidence?.()}
            />
          ) : null}
          {closed && <span className="ticket-evidence-summary">{closed}</span>}
        </div>
      )}
    </>
  );
}

function ProofButton({
  onClick,
  children,
}: {
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <span className="plan-review-proof">
      <Button variant="ghost" size="compact" onClick={onClick}>
        {children}
        <DesktopIcon name="ChevronRight" size={14} />
      </Button>
    </span>
  );
}

/** What a report said, folded away. */
function Disclosure({
  brief,
  label,
  end,
}: {
  brief: string | undefined;
  label: string;
  end?: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <div className="ticket-decision-row plan-review-next">
        {brief && (
          <span className="plan-review-disclosure">
            <Button
              variant="ghost"
              size="compact"
              aria-expanded={open}
              onClick={() => setOpen(!open)}
            >
              <DesktopIcon
                name={open ? "ChevronDown" : "ChevronRight"}
                size={14}
              />
              {label}
            </Button>
          </span>
        )}
        {end}
      </div>
      {open && brief && (
        <div className="ticket-decision-report">
          <MarkdownDocument source={brief} />
        </div>
      )}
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
          size="compact"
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
        <p className="plan-review-note">
          {writing.starting
            ? `${who} starts the report by itself.`
            : `${who} is writing the report.`}
        </p>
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
          {writing.starting ? "Undo" : "Stop"}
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
  label,
  onKeyDown,
  lip,
  children,
}: {
  label: string;
  lip?: ReactNode;
  onKeyDown?: (event: KeyboardEvent) => void;
  children: ReactNode;
}) {
  return (
    <KitCard asChild variant="summary">
      <section
        className="ticket-decision-card plan-review"
        aria-label={label}
        onKeyDown={onKeyDown}
      >
        <div className="ticket-decision-sheet">{children}</div>
        {lip && <div className="ticket-decision-lip">{lip}</div>}
      </section>
    </KitCard>
  );
}
