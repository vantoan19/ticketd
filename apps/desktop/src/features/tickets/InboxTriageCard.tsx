import { RecordAgentFace } from "@/features/agents/RecordAgentFace";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useSources } from "@/features/settings/sources/use-sources";
import { Skeleton } from "@/components/ui/skeleton";
import { onInboxAction } from "./inbox-commands";
import { AgentContext } from "./ticket-agent-context";
import { workspaceClient } from "@/lib/api/workspace";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useInboxAction } from "./use-inbox-action";
import {
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import { Card, CardFooter } from "@/components/ui/card";
import { FailureAlert } from "@/components/ui/failure-alert";
import { StatusDot } from "@/components/ui/status-dot";
import {
  Popover,
  PopoverBody,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { Tooltip } from "@/components/ui/tooltip";
import { client, type Evidence, type Ticket } from "@/lib/api/client";
import { classifyGithubPullRequest } from "@/lib/api/github-pull-requests";
import { latestReviewReport } from "@/lib/api/progress";
import { read, skip, useRead } from "@/lib/workspace-reads";
import { ofTotal, plural } from "@/lib/format";
import { OpenTicket, useTicket, useTicketChanged } from "./open-ticket";
import { inboxClient } from "@/lib/api/inbox";
import { editingBlockedReason, useWorkspaceState } from "@/lib/workspace-state";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useEditingHarness } from "@/features/chats/editing-harness";
import { Time } from "@/components/ui/time";
import {
  shortcutLabel,
  matchesShortcut,
  ariaKeyShortcuts,
} from "@/lib/shortcuts";
import { reviewCheckSummary } from "./acceptance-section";
import { OpenChecks } from "./TicketReviewProof";
import { BlockerList } from "./BlockerList";
import { Snooze } from "./Snooze";
import { selectedReviewNumber, useInboxTriage } from "./inbox-triage-context";
import { useInboxAttention } from "./use-inbox-attention";
import { TicketNavigation } from "./navigation";
import { progressBrief } from "./progress-brief";
import { requestTicketUpdate } from "./activity-composer-request";
import { RailRow } from "./RailSection";
import { StatusIcon } from "./StatusIcon";
import { SourceLink } from "./SourceLink";
import { statusWord } from "@/lib/statuses";
import {
  completeTicketReview,
  openBlockersLabel,
  orderPrerequisiteBlockers,
  unresolvedPrerequisiteBlockers,
  useTicketReviewDecision,
  completeReviewOutcome,
  restoreReviewOutcome,
  type ReviewPrerequisite,
  type TicketReviewDecision,
} from "./use-ticket-review-decision";
import { CheckAgainButton } from "./CheckAgain";
import { CHANGED_AFTER_CHECK, outdatedLine } from "./check-words";
import { TicketSendBackForm } from "./TicketSendBackForm";
import {
  reviewClosingSource,
  reviewCompletionReason,
  summarize,
  snoozeInstant,
  ticketUnavailable,
  type Entry,
  type SnoozeChoice,
} from "./inboxModel";

const inboxReviewReportRead = read({
  key: "inbox-review-report",
  call: ({
    reference,
    reviewNumber,
  }: {
    reference: string;
    reviewNumber: number;
  }) => latestReviewReport(reference, reviewNumber),
  failure: "load the review report",
});

export function InboxTriageCard() {
  const selection = useInboxTriage()?.selection;
  const entry = selection?.kind === "entry" ? selection.entry : null;
  const review = entry?.kind === "status" && entry.to_value === "In review";
  const { value: ticket, failure } = useTicket(review ? entry.reference : null);
  if (!entry) return null;
  return (
    <div className="inbox-triage-document" key={entry.id}>
      <Card variant="triage" aria-label="Inbox triage" role="region">
        {review && ticket && !failure ? (
          <OpenTicket reference={entry.reference} seed={ticket}>
            <InboxReviewTriage entry={entry} />
          </OpenTicket>
        ) : (
          <InboxTriage />
        )}
      </Card>
    </div>
  );
}

function InboxReviewTriage({ entry }: { entry: Entry }) {
  const attention = useInboxAttention();
  const triage = useInboxTriage();
  const [restoredNumber, setRestoredNumber] = useState<number>();
  // A guarded Undo returns the new number before the Inbox projection refreshes.
  const reviewNumber = restoredNumber ?? selectedReviewNumber(entry, attention);
  const reviewDecision = useTicketReviewDecision(true, undefined, {
    line: triage?.line,
    reviewNumber,
    afterUndo: (restored) => {
      if (restored.status_history_number === undefined) return;
      setRestoredNumber(restored.status_history_number);
      return attention?.restoreReview?.(entry, restored.status_history_number);
    },
  });
  const selection = triage?.selection;
  const handledAsk = useRef<typeof selection>(null);
  useLayoutEffect(() => {
    if (
      selection?.kind !== "entry" ||
      !selection.askForChange ||
      selection === handledAsk.current ||
      !reviewDecision.canSend
    )
      return;
    handledAsk.current = selection;
    if (!reviewDecision.draft) reviewDecision.openSendBack();
  }, [reviewDecision, selection]);
  return (
    <InboxTriage
      reviewDecision={reviewDecision}
      reviewNumber={reviewNumber}
      onReviewRestored={setRestoredNumber}
    />
  );
}

function InboxTriage({
  reviewDecision,
  reviewNumber,
  onReviewRestored,
}: {
  reviewDecision?: TicketReviewDecision;
  reviewNumber?: number | undefined;
  onReviewRestored?: (number: number) => void;
}) {
  const triage = useInboxTriage();
  const attention = useInboxAttention();
  const openTicket = useContext(TicketNavigation);
  const editingHarness = useEditingHarness();
  const agentContext = useContext(AgentContext);
  const blocked = editingBlockedReason(useWorkspaceState());
  const [snoozeRequest, setSnoozeRequest] = useState(0);
  const sequence = useRef(0);
  const selection = triage?.selection;
  const original = selection?.kind === "entry" ? selection.entry : null;
  const entry =
    attention?.entries.find((item) => item.id === original?.id) ?? original;
  const reference = entry?.reference ?? null;
  const isReview = entry?.kind === "status" && entry.to_value === "In review";
  const record = useTicket(reference).value;
  // Undefined until the Ticket is read; null once the core says it is gone.
  const ticket = record ?? undefined;
  const activeReview =
    isReview &&
    !ticket?.trashed &&
    ticket?.status === "In review" &&
    reviewNumber !== undefined &&
    ticket.status_history_number === reviewNumber;
  const reviewReport = useRead(
    inboxReviewReportRead,
    activeReview && reference && reviewNumber !== undefined
      ? { reference, reviewNumber }
      : skip,
  );
  const report =
    activeReview && !reviewReport.failure ? reviewReport.value : undefined;
  const changed = useTicketChanged();
  const read = entry?.read ?? true;
  const ticketReason = blocked ?? ticketUnavailable(record);
  // A reminder is the person's own: a Ticket in Trash keeps it, so Clear and
  // Snooze work there while Reply and status changes still need a restore.
  const reminderReason =
    blocked ?? ticketUnavailable(record, { allowTrashed: true });
  const agent = report ? report.editing_agent : entry?.editing_agent;
  const harness = editingHarness(agent);
  const { entries: sourceEntries } = useSources();
  const description = entry ? summarize(entry, sourceEntries) : "";
  // An Activity's brief is Markdown; every other line here is already plain.
  const markdownBrief =
    entry?.kind === "activity"
      ? entry.to_value
      : isReview
        ? (report?.brief.text ?? null)
        : (agentContext?.update?.brief.text ?? null);
  const latestBrief = markdownBrief ?? description;
  // A Ticket the core says is gone has nothing left to wait for.
  const gone = reference !== null && record === null;
  const ready =
    !entry ||
    gone ||
    (isReview
      ? !activeReview || report !== undefined || !!reviewReport.failure
      : agentContext?.ready === true);
  const [bodySnapshot, setBodySnapshot] = useState({
    selection,
    ready,
    brief: latestBrief,
    markdown: markdownBrief !== null,
  });
  if (
    !isReview &&
    (bodySnapshot.selection !== selection || (!bodySnapshot.ready && ready))
  )
    setBodySnapshot({
      selection,
      ready,
      brief: latestBrief,
      markdown: markdownBrief !== null,
    });
  const shown =
    !isReview && bodySnapshot.selection === selection
      ? bodySnapshot
      : { brief: latestBrief, markdown: markdownBrief !== null };
  // Reply quotes the brief as written.
  const brief = shown.brief;
  const sendButton = useRef<HTMLButtonElement>(null);
  const sendField = useRef<HTMLTextAreaElement>(null);
  const result = useRef<HTMLDivElement>(null);
  const draft = reviewDecision?.draft;
  const drafting = !!draft;
  const sentBack =
    reviewDecision?.decision?.kind === "sent back"
      ? reviewDecision.decision
      : null;
  const [completed, setCompleted] = useState<{
    entryId: number;
    ticket: Ticket;
  } | null>(null);
  const showCompletion =
    completed !== null &&
    isReview &&
    entry?.id === completed.entryId &&
    (ticket?.status_history_number ?? 0) <=
      (completed.ticket.status_history_number ?? 0);
  const showResult = !!sentBack || showCompletion;
  useLayoutEffect(() => {
    if (drafting) sendField.current?.focus();
    if (showResult && document.activeElement === document.body)
      result.current?.focus();
  }, [drafting, showResult]);
  const restoreSendFocus = useRef(false);
  useLayoutEffect(() => {
    if (drafting || !restoreSendFocus.current) return;
    restoreSendFocus.current = false;
    sendButton.current?.focus();
  }, [drafting]);
  const [evidenceState, setEvidenceState] = useState<{
    reference: string;
    items: Evidence[];
    reviewPrNumber: number | null;
    error: FailureDescription | null;
  } | null>(null);
  const [evidenceAttempt, setEvidenceAttempt] = useState(0);
  useEffect(() => {
    if (!reference || (isReview && !activeReview)) return;
    let active = true;
    void client.evidence(reference, 0).then(
      async (items) => {
        if (!active) return;
        const reviewPr = isReview
          ? items.find((item) => item.kind === "pull_request")
          : undefined;
        const key = reviewPr
          ? await classifyGithubPullRequest(reviewPr.value).catch(() => null)
          : null;
        if (active)
          setEvidenceState({
            reference,
            items: items.filter(
              (item) =>
                item.kind === "pull_request" || item.kind === "verification",
            ),
            reviewPrNumber: key?.number ?? null,
            error: null,
          });
      },
      (reason: unknown) => {
        if (active)
          setEvidenceState({
            reference,
            items: [],
            reviewPrNumber: null,
            error: describeFailure(reason, "load the evidence"),
          });
      },
    );
    return () => {
      active = false;
    };
  }, [reference, isReview, activeReview, evidenceAttempt]);
  const isReminder = entry?.kind === "reminder";
  const orderedBlockers = activeReview ? orderPrerequisiteBlockers(record) : [];
  const openBlockers = activeReview
    ? unresolvedPrerequisiteBlockers(record)
    : [];
  const openBlockerCount = openBlockers.length;
  const checks = isReview && shown.markdown ? reviewCheckSummary(brief) : null;
  const summaryBrief = checks ? checks.summary.trim() : brief;
  const previewStatus = ticket ?? {
    status: activeReview ? "In review" : (entry?.to_value ?? ""),
    project_status: entry?.to_project_status,
  };
  const previewText =
    activeReview && report === null
      ? "No review report is available for this cycle."
      : summaryBrief
        ? shown.markdown
          ? progressBrief(summaryBrief)
          : summaryBrief
        : "";
  // The one report of a write, with the Ticket the write returned.
  async function reload(returned?: Ticket) {
    attention?.reload();
    await changed(returned);
  }
  const { pending, perform } = useInboxAction(reload, triage?.line);
  function mark(next: boolean) {
    if (blocked || pending || !entry) return;
    const before = read;
    const requestId = crypto.randomUUID();
    const undoId = crypto.randomUUID();
    const set = (value: boolean, id: string) =>
      inboxClient.setRead([entry.id], value, id);
    void perform(
      `Marked ${reference ?? "entry"} ${next ? "read" : "unread"}`,
      () => set(next, requestId),
      () => set(before, undoId),
    );
  }
  function remind(choice: SnoozeChoice) {
    if (reminderReason || !reference || pending) return Promise.resolve();
    const due = snoozeInstant(choice, new Date());
    const beforeRead = read;
    const id = crypto.randomUUID();
    const readId = crypto.randomUUID();
    const undoId = crypto.randomUUID();
    const undoReadId = crypto.randomUUID();
    // Capture once, before any write. Retry reuses both this value and all request IDs.
    let before: string | null | undefined;
    return perform(
      `Reminder set for ${reference}`,
      async () => {
        if (before === undefined)
          before = await inboxClient.reminder(reference);
        await inboxClient.snooze(reference, due, id);
        if (entry && !isReminder)
          await inboxClient.setRead([entry.id], true, readId);
      },
      async () => {
        await inboxClient.snooze(reference, before ?? null, undoId);
        if (entry)
          await inboxClient.setRead([entry.id], beforeRead, undoReadId);
      },
    );
  }
  function primary() {
    if (!entry || blocked || pending || draft || reviewDecision?.pending)
      return;
    if (!isReview && !isReminder) {
      mark(true);
      return;
    }
    if (primaryReason || !reference) return;
    if (isReview && reviewDecision && !reviewDecision.canMove) return;
    const id = crypto.randomUUID();
    const undoId = crypto.randomUUID();
    if (isReview) {
      if (!activeReview || reviewNumber === undefined) return;
      let completionNumber = 0;
      let decisionId: string | undefined;
      let restoredNumber: number | undefined;
      void perform(
        (written) =>
          `Moved ${reference} to ${written ? statusWord(written) : "Done"}`,
        async () => {
          const result = ticket
            ? await completeReviewOutcome(ticket, reviewNumber, id)
            : {
                ticket: await completeTicketReview(reference, reviewNumber, id),
                decisionId: undefined,
              };
          const updated = result.ticket;
          decisionId = result.decisionId;
          completionNumber = updated.status_history_number ?? 0;
          setCompleted({ entryId: entry.id, ticket: updated });
          return updated;
        },
        // The Ticket the Undo wrote is reported at once; the Inbox's own record
        // that this review needs you again follows, and fails on its own.
        async () => {
          const restored = await restoreReviewOutcome(
            reference,
            completionNumber,
            undoId,
            decisionId,
          );
          setCompleted(null);
          restoredNumber = restored.status_history_number;
          if (restoredNumber !== undefined) onReviewRestored?.(restoredNumber);
          return restored;
        },
        undefined,
        {
          action: `show ${reference} under Needs you again`,
          run: async () => {
            if (restoredNumber !== undefined)
              await attention?.restoreReview?.(entry, restoredNumber);
          },
        },
      );
    } else {
      let before: string | null | undefined;
      void perform(
        `Cleared reminder for ${reference}`,
        async () => {
          if (before === undefined)
            before = await inboxClient.reminder(reference);
          await inboxClient.snooze(reference, null, id);
        },
        () => inboxClient.snooze(reference, before ?? null, undoId),
      );
    }
  }
  function reply() {
    if (!ticketReason && reference) requestTicketUpdate(reference, brief);
  }
  useLayoutEffect(() => {
    if (!selection) return;
    return onInboxAction((action) => {
      if (action === "primary") primary();
      else if (action === "reply") reply();
      else if (action === "read") mark(!read);
      else if (action === "remind" && !reminderReason)
        setSnoozeRequest((n) => n + 1);
    });
  });
  useLayoutEffect(() => {
    if (!selection) return;
    const onKey = (event: KeyboardEvent) => {
      const target = event.target;
      if (
        event.defaultPrevented ||
        event.isComposing ||
        event.repeat ||
        !(target instanceof HTMLElement) ||
        target.closest(
          'input,textarea,select,[contenteditable="true"],[role="textbox"],[role="dialog"],[role="alertdialog"],[role="menu"],[role="listbox"],[data-inbox-chat]',
        )
      )
        return;
      if (event.key.toLowerCase() === "g" && !event.metaKey && !event.ctrlKey) {
        sequence.current = Date.now();
        return;
      }
      if (Date.now() - sequence.current < 1000) {
        sequence.current = 0;
        return;
      }
      let action: (() => void) | undefined;
      if (matchesShortcut(event, "inbox-primary")) action = primary;
      else if (
        matchesShortcut(event, "ticket-review-send-back") &&
        activeReview &&
        reviewDecision?.canSend &&
        !draft &&
        !pending
      ) {
        action = reviewDecision.openSendBack;
      } else if (matchesShortcut(event, "inbox-read")) {
        // A focused Inbox row handles E for its own entry.
        if (target.closest(".inbox-ticket")) return;
        action = () => mark(!read);
      } else if (matchesShortcut(event, "inbox-reply")) action = reply;
      else if (matchesShortcut(event, "inbox-remind"))
        action = () => {
          if (!reminderReason) setSnoozeRequest((n) => n + 1);
        };
      if (action) {
        event.preventDefault();
        event.stopPropagation();
        action();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  });
  // A Chat entry opens its Chat beside the list, with no triage card.
  if (selection?.kind !== "entry") return null;
  const reviewSource = activeReview ? reviewClosingSource(ticket) : null;
  const primaryReason = isReview
    ? (blocked ?? reviewCompletionReason(record, reviewNumber))
    : isReminder
      ? reminderReason
      : blocked;
  const outdated = activeReview ? reviewDecision?.outdated : null;
  // No way on from this review: there is no move to offer.
  const noMove = activeReview && !!reviewDecision && !reviewDecision.moveLabel;
  const primaryLabel = isReview
    ? (reviewDecision?.moveLabel ?? "Move to Done")
    : isReminder
      ? "Clear reminder"
      : "Mark read";
  const hasEvidence =
    (!isReview || activeReview) &&
    evidenceState?.reference === reference &&
    (evidenceState.error !== null || evidenceState.items.length > 0);
  // Records with no pull request to open read as one line that leads to them.
  const proof =
    hasEvidence &&
    !evidenceState.error &&
    !evidenceState.items.some((item) => item.kind === "pull_request")
      ? evidenceState.items[0]
      : undefined;
  const proofInHeader =
    isReview && hasEvidence && !proof && !evidenceState.error;
  const reviewPrLabel = evidenceState?.reviewPrNumber
    ? `#${evidenceState.reviewPrNumber}`
    : "PR";
  const reviewVerifications = proofInHeader
    ? evidenceState.items.filter((item) => item.kind === "verification")
    : [];
  const previewItems = proofInHeader
    ? evidenceState.items
        .filter((item) => item.kind === "pull_request")
        .slice(0, 1)
    : (evidenceState?.items.slice(0, 2) ?? []);
  const evidencePreview = hasEvidence && !proof && (
    <div
      className="inbox-triage-evidence"
      data-slot="triage-evidence"
      data-review={proofInHeader || undefined}
      role={proofInHeader ? "group" : undefined}
      aria-label={proofInHeader ? "Review evidence" : undefined}
    >
      {evidenceState.error ? (
        <>
          <span>{evidenceState.error.title}</span>
          <Button
            variant="link"
            size="inline"
            onClick={() => setEvidenceAttempt((n) => n + 1)}
          >
            Retry
          </Button>
        </>
      ) : (
        <>
          {previewItems.map((item) => (
            <Tooltip key={item.id} content={`${item.name}: ${item.value}`}>
              {item.kind === "pull_request" ? (
                <Button
                  variant="link"
                  size="inline"
                  aria-label={
                    proofInHeader
                      ? `${reviewPrLabel} · ${item.name || item.value}`
                      : undefined
                  }
                  data-triage-evidence-item=""
                  onClick={() =>
                    void workspaceClient
                      .openLink(item.value)
                      .catch((reason: unknown) =>
                        setEvidenceState({
                          ...evidenceState,
                          error: describeFailure(reason, "open the evidence"),
                        }),
                      )
                  }
                >
                  <span className="inline-flex text-icon-positive">
                    <DesktopIcon name="GitPullRequest" size={14} />
                  </span>
                  <span className="truncate">
                    {proofInHeader ? reviewPrLabel : item.name || item.value}
                  </span>
                </Button>
              ) : (
                <span data-triage-evidence-item="">
                  <span className="inline-flex text-muted-foreground">
                    <DesktopIcon name="ListChecks" size={14} />
                  </span>
                  <span className="truncate">
                    {`${item.name}: ${item.value}`}
                  </span>
                </span>
              )}
            </Tooltip>
          ))}
          {reviewVerifications.length > 0 && (
            <Tooltip
              content={reviewVerifications.slice(0, 2).map((item) => (
                <div key={item.id}>{`${item.name}: ${item.value}`}</div>
              ))}
            >
              <span
                data-triage-evidence-item=""
                role="group"
                aria-label={plural(
                  reviewVerifications.length,
                  "verification record",
                )}
                tabIndex={0}
              >
                <span className="inline-flex text-muted-foreground">
                  <DesktopIcon name="ListChecks" size={14} />
                </span>
                {reviewVerifications.length}
              </span>
            </Tooltip>
          )}
        </>
      )}
    </div>
  );
  const primaryShortcut = "inbox-primary" as const;
  return (
    <>
      <div className="inbox-triage-card" data-mark={agent ? "" : undefined}>
        <div className="inbox-triage-header">
          <div className="inbox-triage-context" data-slot="triage-context">
            {entry?.agent_id ? (
              <RecordAgentFace id={entry.agent_id} />
            ) : (
              agent && <HarnessMark harness={harness} name={agent} decorative />
            )}
            <span className="font-medium">
              {agent ?? (isReminder ? "Your reminder" : "Ticket update")}
            </span>
            {activeReview && <span aria-hidden="true">·</span>}
            {!isReminder &&
              (isReview ? (
                <span className="inbox-triage-status">
                  <StatusIcon
                    status={previewStatus.status}
                    own={previewStatus.project_status}
                    size={14}
                    decorative
                  />
                  {statusWord(previewStatus)}
                </span>
              ) : (
                <span>
                  {entry?.kind === "activity"
                    ? "posted an update"
                    : "changed the status"}
                </span>
              ))}
            <span>·</span>
            <Time value={report?.reported_at ?? entry?.timestamp ?? ""} />
          </div>
          {((activeReview && openBlockerCount > 0) || proofInHeader) && (
            <div className="inbox-triage-meta">
              {activeReview && openBlockerCount > 0 && (
                <InboxBlockersPopover
                  blockers={orderedBlockers}
                  openCount={openBlockerCount}
                  onOpenTicket={openTicket}
                />
              )}
              {proofInHeader && evidencePreview}
            </div>
          )}
        </div>
        {(!ticket || !reference) && (
          <p>
            {reference && <strong>{reference} · </strong>}
            {entry?.title}
          </p>
        )}
        {ready ? (
          previewText && (
            <p
              className="inbox-triage-summary"
              data-review={isReview ? "" : undefined}
            >
              {previewText}
            </p>
          )
        ) : (
          <Skeleton className="mt-2 h-12 w-full" />
        )}
        {outdated && (
          <p className="inbox-triage-reason" data-slot="triage-reason">
            <StatusDot tone="attention" size={6} /> {CHANGED_AFTER_CHECK}
          </p>
        )}
        {ready && (outdated || checks) && (
          <OpenChecks
            checks={[
              ...(outdated ? [outdatedLine(outdated)] : []),
              ...(checks?.checks ?? []),
            ]}
          />
        )}
        {!proofInHeader && evidencePreview}
        {proof && (
          <Button
            type="button"
            variant="ghost"
            size="compact"
            data-triage-proof=""
            onClick={(event) => showEvidence(event.currentTarget)}
          >
            <DesktopIcon name="ListChecks" />
            <span className="truncate">{`${proof.name} · ${proof.value}`}</span>
            <DesktopIcon name="ChevronRight" size={12} />
          </Button>
        )}
        {activeReview && reviewReport.failure && (
          <FailureAlert
            size="compact"
            failure={reviewReport.failure}
            onRetry={reviewReport.retry}
          />
        )}
        {ticketReason && (
          <p className="inbox-triage-reason" data-slot="triage-reason">
            {ticketReason}
          </p>
        )}
      </div>
      <div className="inbox-triage-lip" data-form={draft ? "" : undefined}>
        {draft && reviewDecision ? (
          <TicketSendBackForm
            field={sendField}
            brief={draft.brief}
            label={reviewDecision.sendLabel}
            changed={reviewDecision.sendChanged}
            instead={reviewDecision.sendInstead}
            sourceName={
              ticket?.source?.ownership === "external"
                ? ticket.source.provider_name
                : undefined
            }
            destination={reviewDecision.returnDestination.value}
            retryDestination={
              reviewDecision.returnDestination.failure
                ? reviewDecision.returnDestination.retry
                : undefined
            }
            pending={reviewDecision.pending}
            disabled={!reviewDecision.canSend}
            onChange={reviewDecision.updateDraft}
            onSubmit={reviewDecision.sendBack}
            onCancel={() => {
              restoreSendFocus.current = true;
              reviewDecision.cancelSendBack();
            }}
          />
        ) : (
          <>
            {showResult && (
              <div
                className="inbox-triage-result"
                ref={result}
                tabIndex={-1}
                role="status"
              >
                <p className="font-medium">
                  {sentBack
                    ? `Asked for a change · ${sentBack.destination}`
                    : `Moved to ${completed ? statusWord(completed.ticket) : "Done"}`}
                </p>
                {sentBack && (
                  <p className="whitespace-pre-wrap">{sentBack.brief}</p>
                )}
              </div>
            )}
            <CardFooter
              size="wide"
              leading={
                isReview || isReminder || read ? (
                  <Tooltip
                    content={blocked ?? (read ? "Mark unread" : "Mark read")}
                    shortcut={shortcutLabel("inbox-read")}
                  >
                    <span>
                      <Button
                        variant="ghost"
                        size="compact"
                        disabled={!!blocked || pending}
                        aria-keyshortcuts={ariaKeyShortcuts("inbox-read")}
                        onClick={() => mark(!read)}
                      >
                        {read ? (
                          <DesktopIcon name="Circle" size={14} />
                        ) : (
                          <DesktopIcon name="Check" size={14} />
                        )}
                        {read ? "Mark unread" : "Mark read"}
                        <ButtonKeyHint>
                          {shortcutLabel("inbox-read")}
                        </ButtonKeyHint>
                      </Button>
                    </span>
                  </Tooltip>
                ) : null
              }
              trailing={
                <>
                  <Snooze
                    entry={{ reference: reference ?? "Chat" }}
                    openRequest={snoozeRequest}
                    snooze={remind}
                    label={isReminder ? "Snooze" : "Remind"}
                    disabled={!!reminderReason || pending}
                    disabledReason={reminderReason}
                  />
                  <Tooltip
                    content={ticketReason ?? "Reply on this Ticket"}
                    shortcut={shortcutLabel("inbox-reply")}
                  >
                    <span>
                      <Button
                        variant="ghost"
                        size="compact"
                        disabled={!!ticketReason || pending}
                        aria-keyshortcuts={ariaKeyShortcuts("inbox-reply")}
                        onClick={reply}
                      >
                        <DesktopIcon name="MessageSquare" size={14} />
                        Reply
                        <ButtonKeyHint>
                          {shortcutLabel("inbox-reply")}
                        </ButtonKeyHint>
                      </Button>
                    </span>
                  </Tooltip>
                  {activeReview && reviewDecision && (
                    <Button
                      ref={sendButton}
                      type="button"
                      variant="outline"
                      size="compact"
                      data-triage-send-back=""
                      disabled={!reviewDecision.canSend || pending}
                      aria-keyshortcuts={ariaKeyShortcuts(
                        "ticket-review-send-back",
                      )}
                      onClick={reviewDecision.openSendBack}
                    >
                      {reviewDecision.sendLabel}
                    </Button>
                  )}
                  {showCompletion && entry && triage?.nextPlanReview && (
                    <Button
                      size="compact"
                      onClick={() => triage.nextPlanReview?.(entry)}
                    >
                      Next review
                    </Button>
                  )}
                  {!showResult && reviewSource && (
                    <Button asChild variant="ghost" size="compact-wrap">
                      <SourceLink url={reviewSource.url}>
                        Open on {reviewSource.provider_name}
                      </SourceLink>
                    </Button>
                  )}
                  {!showResult && outdated && ticket && (
                    <CheckAgainButton ticket={ticket} />
                  )}
                  {!showResult &&
                    !reviewSource &&
                    !noMove &&
                    (isReview || isReminder || !read) && (
                      <Tooltip
                        content={
                          primaryReason ??
                          (activeReview && openBlockerCount > 0
                            ? `${primaryLabel} (${openBlockersLabel(openBlockerCount)})`
                            : primaryLabel)
                        }
                        shortcut={shortcutLabel(primaryShortcut)}
                      >
                        <span>
                          <Button
                            size="compact"
                            aria-keyshortcuts={ariaKeyShortcuts(
                              primaryShortcut,
                            )}
                            disabled={pending || !!primaryReason}
                            onClick={primary}
                          >
                            <DesktopIcon name="Check" size={14} />
                            {pending ? "Saving…" : primaryLabel}
                            <ButtonKeyHint>
                              {shortcutLabel(primaryShortcut)}
                            </ButtonKeyHint>
                          </Button>
                        </span>
                      </Tooltip>
                    )}
                </>
              }
            />
          </>
        )}
      </div>
    </>
  );
}

/** Brings the Ticket's Evidence, below the card, into view and focus. */
function showEvidence(from: HTMLElement) {
  const list = from
    .closest(".detail-scroll")
    ?.querySelector<HTMLElement>(
      ".detail-content:not([hidden]) .evidence-section",
    );
  if (!list) return;
  list.tabIndex = -1;
  list.scrollIntoView({ block: "center" });
  list.focus({ preventScroll: true });
}

function InboxBlockersPopover({
  blockers,
  openCount,
  onOpenTicket,
}: {
  blockers: ReviewPrerequisite[];
  openCount: number;
  onOpenTicket: ((reference: string) => void) | null;
}) {
  const [open, setOpen] = useState(false);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button
          type="button"
          variant="attention"
          size="compact-caption"
          data-triage-blockers=""
          aria-label={openBlockersLabel(openCount)}
        >
          <StatusDot tone="attention" size={6} />
          {plural(openCount, "blocker")}
        </Button>
      </PopoverTrigger>
      <PopoverContent align="start" aria-label="Blockers" variant="form-footer">
        <PopoverBody>
          <BlockerList rows={blockers}>
            {(row) => (
              <RailRow
                icon={
                  <StatusIcon
                    status={row.status}
                    own={row.project_status}
                    decorative
                  />
                }
                disabled={!onOpenTicket}
                onClick={() => {
                  setOpen(false);
                  onOpenTicket?.(row.reference);
                }}
              >
                <span>
                  {row.reference} {row.title}
                </span>
                <span className="text-muted-foreground">
                  {" "}
                  · {statusWord(row)}
                </span>
              </RailRow>
            )}
          </BlockerList>
          <p className="text-muted-foreground">
            {ofTotal(openCount, blockers.length)} still open
          </p>
        </PopoverBody>
      </PopoverContent>
    </Popover>
  );
}
