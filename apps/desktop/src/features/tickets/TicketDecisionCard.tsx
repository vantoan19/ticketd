import {
  useContext,
  useEffect,
  useEffectEvent,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { ChevronDown, ChevronUp } from "@/lib/icons";
import {
  ariaKeyShortcuts,
  matchesShortcut,
  shortcutLabel,
} from "@/lib/shortcuts";
import type { LatestUpdate } from "@/lib/api/progress";
import { client, type ReviewDelivery } from "@/lib/api/client";
import { toFailure } from "@/lib/api/bridge-failure";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { editingBlockedReason, useWorkspaceState } from "@/lib/workspace-state";
import { externalSource } from "./ticket-source";
import { TicketReviewProof } from "./TicketReviewProof";
import { TicketReply } from "./TicketReply";
import { TicketNeedsInfo } from "./TicketNeedsInfo";
import { waitsForInfo } from "./ticket-outcomes";
import { TicketSendBackForm } from "./TicketSendBackForm";
import { DraftRecoveryGate } from "@/lib/draft-recovery-context";
import {
  type NextReview,
  type TicketReviewDecision,
} from "./use-ticket-review-decision";
import { SourceLink } from "./SourceLink";
import { StatusIcon } from "./StatusIcon";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import { Card, CardFooter } from "@/components/ui/card";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureState } from "@/components/ui/failure-alert";
import { Time } from "@/components/ui/time";
import { StatusDot, type StatusDotTone } from "@/components/ui/status-dot";
import { RecordAgentFace } from "@/features/agents/RecordAgentFace";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useEditingHarness } from "@/features/chats/editing-harness";
import { MarkdownDocument } from "@/features/markdown/MarkdownDocument";
import { acceptanceSection, reviewCheckSummary } from "./acceptance-section";
import { withoutBom } from "./mention-passage";
import { useOpenTicket } from "./open-ticket";
import { InspectingChatId } from "./navigation";
import { AgentContext } from "./ticket-agent-context";
import { useInboxTriage } from "./inbox-triage-context";
import { TicketAgentCard } from "./TicketAgentCard";
import {
  agentCardName,
  isSolelyInspectingChat,
  showsTrackedWork,
} from "./ticket-agent-state";
import { splitReportLead } from "./report-lead";
import { DecisionCardContent } from "./decision-card-motion";
import { CheckAgainButton } from "./CheckAgain";
import { outdatedLine } from "./check-words";
import { StepCard } from "./StepCard";
import { useStepState } from "./step-state";
import { NewUpdateDot } from "./NewUpdateDot";
import { RecordOriginLine } from "./RecordOriginLine";
import { updateAuthor } from "./record-origin";
import { isNewUpdate } from "./ticket-seen-time";
import { useClampedFocus } from "@/components/ui/use-clamped-focus";
import { revealFocusedInDetail } from "./detail-scroll";
import "./ticket-decision-card.css";

export type DecisionFocus = { element: Element | null; moved: boolean };

export function TicketDecisionCard({
  active,
  peeking,
  seenTime,
  onAcceptance,
  onEvidence,
  onOpenUpdate,
  onRepresentedUpdate,
  blockers,
  doneFallback,
  select,
  reviewDecision,
  decisionFocusRef,
}: {
  active: boolean;
  peeking: boolean;
  seenTime: number | null;
  onAcceptance: (offset: number) => void;
  onEvidence: () => void;
  onOpenUpdate: (id: string) => void;
  onRepresentedUpdate: (update: LatestUpdate | null) => void;
  blockers: ReactNode;
  doneFallback?: ReactNode;
  select: (reference: string) => void;
  reviewDecision: TicketReviewDecision;
  decisionFocusRef: RefObject<DecisionFocus | null>;
}) {
  const { record: ticket, opening } = useOpenTicket();
  const agent = useContext(AgentContext);
  const blocked = editingBlockedReason(useWorkspaceState()) !== null;
  const latestUpdate = useOpenTicket("latestUpdate");
  const latestReport =
    latestUpdate.value === undefined
      ? (ticket.progress_summary ?? null)
      : latestUpdate.value;
  const who = ticket.place?.step.who?.kind;
  const review =
    !ticket.trashed &&
    ticket.status === "In review" &&
    (who === undefined || who === "you");
  const check = review ? ticket.place?.check : undefined;
  // A passed check counts for what it looked at, and nothing linked since.
  const outdated = check?.passed && check.outdated ? check : null;
  const reviewReport = useOpenTicket("reviewReport", active && review);
  const update = reviewReport.value ?? latestReport;
  const {
    canMove,
    canSend,
    cancelSendBack,
    decision,
    draft,
    moveToDone,
    moveLabel,
    moveInstead,
    sendLabel,
    sendChanged,
    sendInstead,
    openSendBack,
    openHandoffChat,
    pending,
    replaceNextReview,
    reviewVisible,
    retryHandoff,
    returnDestination,
    sendBack,
    updateDraft,
  } = reviewDecision;
  const card = useRef<HTMLElement>(null);
  const sendButton = useRef<HTMLButtonElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const restoreSendFocus = useRef(false);
  const restoreWorkFocus = useRef(false);
  const next = useRef<HTMLAnchorElement>(null);
  const queueMessage = useRef<HTMLParagraphElement>(null);
  const reference = ticket.reference;
  const owner = externalSource(ticket);
  const acceptance = useMemo(
    () => (review ? acceptanceSection(withoutBom(ticket.body)) : null),
    [review, ticket.body],
  );
  const criteria = ((acceptance?.total ?? 0) > 0 || blockers) && (
    <div className="ticket-decision-row ticket-report-meta">
      {acceptance && acceptance.total > 0 && (
        <Button
          type="button"
          variant="ghost"
          size="compact"
          aria-label={`Acceptance ${acceptance.done} of ${acceptance.total}`}
          onClick={() => onAcceptance(acceptance.start)}
          data-complete={acceptance.done === acceptance.total || undefined}
        >
          <DesktopIcon name="ListChecks" size={14} />
          <span className="ticket-acceptance-long">
            Acceptance {acceptance.done} of {acceptance.total}
          </span>
          <span className="ticket-acceptance-short" aria-hidden="true">
            {acceptance.done}/{acceptance.total}
          </span>
        </Button>
      )}
      {acceptance && acceptance.total > 0 && blockers && (
        <span className="ticket-meta-sep" aria-hidden="true" />
      )}
      {blockers}
    </div>
  );
  const inspectingChatId = useContext(InspectingChatId);
  const rawAgentState =
    agent?.reference === reference &&
    (agent.openedWithCard || (agent.ready && showsTrackedWork(agent.state)))
      ? agent.state
      : null;
  const agentState =
    inspectingChatId &&
    rawAgentState &&
    isSolelyInspectingChat(rawAgentState, inspectingChatId)
      ? null
      : rawAgentState;
  const decided =
    !review &&
    !ticket.trashed &&
    (decision?.kind === "sent back" ||
      (decision?.kind === "done" &&
        (!!decision.label || ticket.status === "Done")));
  const writingBack = draft !== null;
  const resultShown = decided && agentState?.kind !== "request";
  const stepState = useStepState(ticket, active);
  // The step's card stands in for what its own Chat says. A request, or work
  // of another Chat, keeps the card it has.
  const step =
    stepState &&
    (!rawAgentState ||
      (rawAgentState.kind !== "request" &&
        isSolelyInspectingChat(rawAgentState, stepState.chat_id))) &&
    // The Chat beside the ticket shows its own work.
    !(
      stepState.standing.kind === "working" &&
      stepState.chat_id !== null &&
      inspectingChatId === stepState.chat_id
    )
      ? stepState
      : null;

  function startMove() {
    if (!canMove || pending) return;
    decisionFocusRef.current = {
      element: document.activeElement,
      moved: false,
    };
    moveToDone();
  }

  function startSendBack() {
    if (!canSend || pending || !draft?.brief.trim()) return;
    decisionFocusRef.current = {
      element: document.activeElement,
      moved: false,
    };
    sendBack();
  }

  const reviewKey = useEffectEvent((event: KeyboardEvent) => {
    const target = event.target;
    const pane =
      card.current?.closest(".ticket-detail") ??
      card.current?.closest(".detail-content");
    if (
      event.defaultPrevented ||
      event.isComposing ||
      event.repeat ||
      !(target instanceof Element) ||
      !pane?.contains(target) ||
      target.closest("[hidden], [inert]") ||
      target.closest(
        "input, textarea, select, [contenteditable]:not([contenteditable=false]), [role=textbox]",
      ) ||
      document.querySelector(
        '[role=dialog]:not([data-state="closed"]), [role=alertdialog]:not([data-state="closed"]), [role=menu]:not([data-state="closed"]), [role=listbox]:not([data-state="closed"], [data-state="closed"] *), [data-slot=popover-content]:not([data-state="closed"])',
      )
    )
      return;
    if (canMove && !outdated && matchesShortcut(event, "ticket-review-done")) {
      event.preventDefault();
      startMove();
    } else if (
      canSend &&
      !writingBack &&
      matchesShortcut(event, "ticket-review-send-back")
    ) {
      event.preventDefault();
      openSendBack();
    }
  });
  useEffect(() => {
    if (!active || !reviewVisible) return;
    const press = (event: KeyboardEvent) => reviewKey(event);
    window.addEventListener("keydown", press);
    return () => window.removeEventListener("keydown", press);
  }, [active, reviewVisible]);
  useLayoutEffect(() => {
    if (!active) return;
    if (resultShown) {
      const origin = decisionFocusRef.current;
      const focused = document.activeElement;
      decisionFocusRef.current = null;
      if (
        origin &&
        (focused === origin.element ||
          (!origin.moved &&
            focused === document.body &&
            (!origin.element?.isConnected ||
              origin.element.closest("[hidden], [inert]"))))
      ) {
        (next.current ?? queueMessage.current)?.focus();
      }
    } else if (writingBack) field.current?.focus();
    else if (restoreSendFocus.current) sendButton.current?.focus();
    restoreSendFocus.current = false;
  }, [active, decisionFocusRef, resultShown, writingBack]);

  const waiting = waitsForInfo(ticket);
  const last = ticket.place?.last_decision;
  const persistentFeedback =
    !ticket.trashed &&
    !review &&
    (last?.kind === "change_requested" || last?.kind === "answered");
  const feedbackId = persistentFeedback ? last?.activity_id : undefined;
  const separateFeedback = useOpenTicket(
    "activityNote",
    feedbackId && feedbackId !== latestReport?.activity_id
      ? feedbackId
      : undefined,
  );
  const feedback =
    feedbackId === latestReport?.activity_id
      ? latestReport
      : separateFeedback.value
        ? {
            activity_id: separateFeedback.value.id,
            brief: { text: separateFeedback.value.brief, truncated: false },
            reported_at: separateFeedback.value.reported_at,
            updated_at: separateFeedback.value.updated_at,
            editing_agent: separateFeedback.value.editing_agent,
            origin: separateFeedback.value.origin,
            supporting_document_id:
              separateFeedback.value.supporting_document_id ?? null,
          }
        : null;
  const hasLatestContent =
    latestReport !== null || Boolean(latestUpdate.failure);
  const selection = useInboxTriage()?.selection;
  const inboxEntry = selection?.kind === "entry" ? selection.entry : null;
  const alreadyPreviewed =
    inboxEntry?.reference === reference &&
    inboxEntry.kind === "activity" &&
    !inboxEntry.deleted &&
    latestReport?.activity_id === inboxEntry.from_value &&
    !latestReport.brief.truncated &&
    !latestUpdate.failure;
  const latest =
    !ticket.trashed &&
    !review &&
    // A duplicate's updates are read in Activity; the work moved elsewhere.
    ticket.status !== "Duplicate" &&
    !alreadyPreviewed &&
    (!peeking ||
      persistentFeedback ||
      ticket.status === "In progress" ||
      agent?.dismissedWork) &&
    (agent?.reference !== reference || agent.ready) &&
    hasLatestContent;
  // Who is at work sits above the newest update, not in its place.
  const alongside =
    !step &&
    agentState !== null &&
    agentState.kind !== "request" &&
    (Boolean(review) || (agentState.kind === "working" && Boolean(latest)));
  // A stopped start is the news; anything else sits above the newest update.
  const stepAbove =
    step !== null &&
    step.standing.kind !== "stopped" &&
    (Boolean(latest) || persistentFeedback);
  useLayoutEffect(() => {
    if (!restoreWorkFocus.current || !active) return;
    restoreWorkFocus.current = false;
    if (card.current) card.current.focus({ preventScroll: true });
    else
      document.getElementById("detail-heading")?.focus({ preventScroll: true });
  }, [active, agentState, latest, stepState]);
  let panel: ReactNode = null;
  const representedUpdate = waiting
    ? latestReport
    : persistentFeedback
      ? feedbackId === latestReport?.activity_id
        ? latestReport
        : null
      : !decided &&
          (review
            ? agentState?.kind !== "request"
            : alongside || stepAbove || (latest && !agentState && !step))
        ? update
        : null;
  useLayoutEffect(() => {
    onRepresentedUpdate(representedUpdate);
  }, [onRepresentedUpdate, representedUpdate]);
  const agentContent = agentState && (
    <TicketAgentCard
      state={agentState}
      reference={reference}
      active={active}
      compact={alongside}
      report={
        (!alongside && review) || agentState.kind === "interrupted"
          ? update
          : null
      }
      onOpenUpdate={onOpenUpdate}
      onDismiss={async (id) => {
        restoreWorkFocus.current = true;
        if (!(await agent?.dismissWork?.(id))) restoreWorkFocus.current = false;
      }}
    />
  );
  const stepContent = (compact: boolean) =>
    step && (
      <StepCard
        key={`${step.visit}:${step.run ?? ""}`}
        step={step}
        ticket={ticket}
        compact={compact}
        active={active}
        onActed={() => {
          restoreWorkFocus.current = true;
        }}
        select={select}
      />
    );
  const stepRibbon = stepAbove && (
    <div className="ticket-review-ribbon" role="region" aria-label="Step">
      {stepContent(true)}
    </div>
  );
  if (waiting) {
    panel = (
      <TicketNeedsInfo key={ticket.id} report={latestReport} select={select} />
    );
  } else if (resultShown && decision) {
    panel = (
      <DecisionPanel
        state={
          decision.kind === "done"
            ? (decision.label ?? "Done")
            : "Change requested"
        }
      >
        <div className="ticket-decision-sheet">
          <p className="ticket-decision-title">
            {decision.kind === "done"
              ? `${decision.label ?? "Done"} · just now · by you`
              : `Change requested · ${decision.destination}`}
          </p>
          {decision.kind === "sent back" && (
            <>
              <blockquote className="ticket-decision-report whitespace-pre-wrap">
                {decision.brief}
              </blockquote>
              {decision.delivery && (
                <ReviewHandoffNote
                  delivery={decision.delivery}
                  onOpen={openHandoffChat}
                  onRetry={retryHandoff}
                />
              )}
            </>
          )}
        </div>
        <div className="ticket-decision-lip">
          <NextReviewAction
            review={decision.nextReview}
            anchor={next}
            message={queueMessage}
            replaceNextReview={replaceNextReview}
            select={select}
          />
        </div>
      </DecisionPanel>
    );
  } else if (step && !stepAbove) {
    panel = (
      <DecisionPanel
        state="Step"
        stateKey={step.standing.kind}
        working={step.standing.kind === "working"}
        cardRef={card}
      >
        {stepContent(false)}
      </DecisionPanel>
    );
  } else if (persistentFeedback) {
    const title = last?.kind === "answered" ? "Answered" : "Change requested";
    panel = (
      <DecisionPanel state={title} variant="well" latest>
        <div className="ticket-decision-sheet">
          {stepRibbon}
          <p className="ticket-decision-title">
            {title} · {ticket.place?.step.name ?? ticket.status}
          </p>
          <TicketReport
            ticketReference={reference}
            review={false}
            select={select}
            update={feedback}
            loading={
              !!feedbackId && !feedback && separateFeedback.value === undefined
            }
            failure={separateFeedback.failure}
            retry={separateFeedback.retry}
            newUpdate={!!feedback && isNewUpdate(feedback, seenTime)}
            onEvidence={onEvidence}
            reply={null}
          />
        </div>
      </DecisionPanel>
    );
  } else if (agentState && !alongside && !step) {
    panel = (
      <DecisionPanel
        state={agentCardName(agentState)}
        stateKey={agentState.kind}
        working={agentState.kind === "working"}
        cardRef={card}
      >
        {agentContent}
      </DecisionPanel>
    );
  } else if (review || latest) {
    panel = (
      <DecisionPanel
        state={review ? "Ready for review" : "Latest update"}
        variant={review ? "summary" : "well"}
        latest={!review}
        working={
          (alongside && agentState?.kind === "working") ||
          step?.standing.kind === "working"
        }
        cardRef={card}
      >
        <div className="ticket-decision-sheet">
          {stepRibbon}
          {alongside && (
            <div
              className="ticket-review-ribbon"
              role="region"
              aria-label={agentCardName(agentState)}
            >
              {agentContent}
            </div>
          )}
          <TicketReport
            ticketReference={reference}
            review={review}
            changed={outdated ? outdatedLine(outdated) : null}
            select={select}
            update={update}
            loading={latestUpdate.value === undefined && !latestUpdate.failure}
            failure={
              reviewReport.failure ??
              (reviewReport.value ? null : latestUpdate.failure)
            }
            retry={
              reviewReport.failure ? reviewReport.retry : latestUpdate.retry
            }
            newUpdate={update !== null && isNewUpdate(update, seenTime)}
            onEvidence={onEvidence}
            reply={
              latest && (
                <DraftRecoveryGate>
                  <TicketReply
                    active={active}
                    disabled={opening || blocked}
                    plain={alongside || stepAbove}
                  />
                </DraftRecoveryGate>
              )
            }
          />
        </div>
        {review && draft && (
          <div className="ticket-decision-lip" data-form="">
            <TicketSendBackForm
              field={field}
              brief={draft.brief}
              label={sendLabel}
              changed={sendChanged}
              instead={sendInstead}
              destination={returnDestination.value}
              retryDestination={
                returnDestination.failure ? returnDestination.retry : undefined
              }
              sourceName={owner?.provider_name}
              meta={criteria}
              pending={pending}
              disabled={!canSend}
              onChange={updateDraft}
              onSubmit={startSendBack}
              onCancel={() => {
                restoreSendFocus.current = true;
                cancelSendBack();
              }}
            />
          </div>
        )}
        {review && !draft && (
          <div className="ticket-decision-lip">
            <CardFooter
              size="tray"
              leading={
                owner ? (
                  <>
                    <Button asChild variant="ghost" size="compact-wrap">
                      <SourceLink url={owner.url}>
                        Open on {owner.provider_name}
                      </SourceLink>
                    </Button>
                    {criteria}
                  </>
                ) : (
                  criteria
                )
              }
              trailing={
                <>
                  <Button
                    ref={sendButton}
                    type="button"
                    variant={owner ? "paper" : "ghost"}
                    size="compact"
                    disabled={!canSend || pending}
                    onClick={openSendBack}
                    aria-keyshortcuts={ariaKeyShortcuts(
                      "ticket-review-send-back",
                    )}
                  >
                    <DesktopIcon name="Undo2" size={14} />
                    {sendLabel}
                    <ButtonKeyHint>
                      {shortcutLabel("ticket-review-send-back")}
                    </ButtonKeyHint>
                  </Button>
                  {moveInstead && !outdated && (
                    <span className="ticket-decision-byline">
                      The saved step was removed. Moves to {moveInstead}{" "}
                      instead.
                    </span>
                  )}
                  {outdated ? <CheckAgainButton ticket={ticket} /> : null}
                  {!outdated && moveLabel && (!owner || canMove) && (
                    <Button
                      type="button"
                      size="compact"
                      disabled={!canMove}
                      busy={pending}
                      onClick={startMove}
                      aria-keyshortcuts={ariaKeyShortcuts("ticket-review-done")}
                    >
                      <DesktopIcon name="Check" size={14} />
                      {moveLabel}
                      <ButtonKeyHint>
                        {shortcutLabel("ticket-review-done")}
                      </ButtonKeyHint>
                    </Button>
                  )}
                </>
              }
            />
          </div>
        )}
      </DecisionPanel>
    );
  }
  const reportOrigin = representedUpdate?.origin;
  const reportHost = reportOrigin?.device_label;
  return (
    <>
      {ticket.status === "Done" && !decided && !ticket.trashed && doneFallback}
      {panel}
      {reportHost && (
        <div className="ticket-decision-origin">
          <RecordOriginLine
            parts={[
              reportOrigin.checkout_label
                ? `Chat on ${reportHost}`
                : `Recorded on ${reportHost}`,
              reportOrigin.checkout_label,
            ]}
          />
        </div>
      )}
    </>
  );
}

function NextReviewAction({
  review,
  anchor,
  message,
  replaceNextReview,
  select,
}: {
  review: NextReview;
  anchor: RefObject<HTMLAnchorElement | null>;
  message: RefObject<HTMLParagraphElement | null>;
  replaceNextReview: TicketReviewDecision["replaceNextReview"];
  select: (reference: string) => void;
}) {
  const checking = useRef(false);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const focusMessage = useRef(false);
  useLayoutEffect(() => {
    if (
      review.kind === "empty" &&
      focusMessage.current &&
      document.activeElement === document.body
    )
      message.current?.focus();
    focusMessage.current = false;
  }, [message, review]);

  async function openNext(origin: HTMLElement) {
    const link = anchor.current;
    if (review.kind !== "next" || checking.current || !link) return;
    const { reference } = review;
    const visible = () =>
      link === anchor.current &&
      link.isConnected &&
      !link.closest("[hidden], [inert]");
    if (!visible()) return;
    checking.current = true;
    // Keep focus on the link while clearing the inline Retry button.
    if (origin !== link && document.activeElement === origin) link.focus();
    setBusy(true);
    setFailure(null);
    let action = `check ${reference} for review`;
    try {
      const candidate = await client
        .showTicket(reference)
        .catch((reason: unknown) => {
          if (toFailure(reason).kind !== "not_found") throw reason;
          return null;
        });
      if (!visible()) return;
      if (
        candidate?.reference === reference &&
        candidate.status === "In review" &&
        !candidate.trashed
      ) {
        select(reference);
        return;
      }
      action = "check what else is in review";
      await replaceNextReview(review, () => {
        if (!visible()) return false;
        focusMessage.current = document.activeElement === link;
        return true;
      });
    } catch (reason) {
      if (visible()) setFailure(describeFailure(reason, action));
    } finally {
      checking.current = false;
      setBusy(false);
    }
  }

  if (review.kind !== "next") {
    return (
      <p
        ref={message}
        tabIndex={-1}
        role="status"
        className="ticket-decision-byline ticket-review-focus"
      >
        {review.kind === "unavailable"
          ? "Couldn't check what else is in review"
          : review.staleReference
            ? `${review.staleReference} is no longer in review`
            : "Nothing else in review"}
      </p>
    );
  }
  const { reference } = review;
  return (
    <>
      <div className="ticket-decision-row">
        <Button asChild variant="paper" size="compact" busy={busy}>
          <a
            ref={anchor}
            className="ticket-review-focus"
            href={`ticketd://ticket/${reference}`}
            onClick={(event) => {
              event.preventDefault();
              void openNext(event.currentTarget);
            }}
          >
            Next to review
            <DesktopIcon name="ArrowRight" size={14} />
          </a>
        </Button>
      </div>
      {failure && (
        <FailureState
          size="inline"
          failure={failure}
          onRetry={(event) => void openNext(event.currentTarget)}
        />
      )}
    </>
  );
}

const unavailableHandoff = {
  no_credit: "This review has no credited Chat.",
  archived: "The credited Chat is archived.",
  trashed: "The credited Chat is in Trash.",
  automation: "An Automation owns the credited Chat.",
  no_session: "The credited Chat has no session to resume.",
  review_changed: "The review has since changed.",
};

function ReviewHandoffNote({
  delivery: { status, problem, can_retry: canRetry },
  onOpen,
  onRetry,
}: {
  delivery: ReviewDelivery;
  onOpen: (chatId: string) => void;
  onRetry: () => Promise<void>;
}) {
  const inspectingChatId = useContext(InspectingChatId);
  const rawChatId = status && "chat_id" in status ? status.chat_id : null;
  const chatId =
    inspectingChatId && rawChatId === inspectingChatId ? null : rawChatId;
  const statusLine = useRef<HTMLDivElement>(null);
  const openChat = useRef<HTMLButtonElement>(null);
  const restoreRetryFocus = useRef(false);
  useLayoutEffect(() => {
    if (canRetry) return;
    if (restoreRetryFocus.current && document.activeElement === document.body) {
      (openChat.current ?? statusLine.current)?.focus();
    }
    restoreRetryFocus.current = false;
  }, [canRetry]);

  let label = "Feedback saved";
  let tone: StatusDotTone = "neutral";
  let detail: string | undefined;
  if (problem) {
    label = "Chat needs attention";
    tone = "attention";
    detail = canRetry
      ? "Retry sending the saved feedback."
      : "Open the Chat to recover delivery.";
  } else if (status?.kind === "unavailable") {
    detail = unavailableHandoff[status.reason];
  } else if (status?.kind === "queued") {
    label = "Feedback queued for Chat";
  } else if (status?.kind === "sending") {
    label = "Delivering feedback to Chat…";
  } else if (status?.kind === "sent") {
    label = "Feedback delivered to Chat";
    tone = "positive";
  } else if (status?.kind === "uncertain") {
    label = "Chat delivery unconfirmed";
    tone = "attention";
    detail = "Open the Chat to check delivery.";
  } else if (status?.kind === "withdrawn") {
    label = "Chat handoff withdrawn";
  }
  return (
    <div className="ticket-review-handoff">
      <div ref={statusLine} role={problem ? "alert" : "status"} tabIndex={-1}>
        <p className="ticket-decision-line font-medium">
          <StatusDot tone={tone} />
          {label}
        </p>
        {detail && (
          <p className="ticket-review-handoff-detail text-muted-foreground">
            {detail}
          </p>
        )}
      </div>
      {(chatId || canRetry) && (
        <div className="ticket-decision-row">
          {chatId && (
            <Button
              ref={openChat}
              variant="paper"
              size="compact"
              onClick={() => onOpen(chatId)}
            >
              Open Chat
            </Button>
          )}
          {canRetry && (
            <Button
              variant="paper"
              size="compact"
              onClick={(event) => {
                restoreRetryFocus.current =
                  document.activeElement === event.currentTarget;
                void onRetry();
              }}
            >
              Retry Chat handoff
            </Button>
          )}
        </div>
      )}
    </div>
  );
}

export function DecisionPanel({
  state,
  stateKey = state,
  working = false,
  variant = "well",
  latest = false,
  cardRef,
  children,
}: {
  state: string;
  stateKey?: string;
  working?: boolean;
  variant?: "summary" | "well";
  latest?: boolean;
  cardRef?: React.Ref<HTMLElement>;
  children: ReactNode;
}) {
  return (
    <Card asChild variant={variant}>
      <section
        className="ticket-decision-card"
        data-latest={latest || undefined}
        data-working={working ? "" : undefined}
        ref={cardRef}
        tabIndex={-1}
        aria-label={state}
      >
        <DecisionCardContent state={stateKey}>{children}</DecisionCardContent>
      </section>
    </Card>
  );
}

const reportMaxHeight = 120;

function ReportClamp({
  reportKey,
  children,
}: {
  reportKey: string;
  children: ReactNode;
}) {
  const proseId = useId();
  const proseRef = useRef<HTMLDivElement>(null);
  const [expandedKey, setExpandedKey] = useState<string | null>(null);
  const [overflows, setOverflows] = useState(false);
  const expanded = expandedKey === reportKey;
  const clamped = overflows && !expanded;
  const onProseFocus = useClampedFocus(
    proseRef,
    clamped,
    () => setExpandedKey(reportKey),
    revealFocusedInDetail,
  );

  useLayoutEffect(() => {
    const node = proseRef.current;
    if (!node) {
      setOverflows(false);
      return;
    }
    const measure = () => {
      setOverflows(node.scrollHeight > reportMaxHeight + 1);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => observer.disconnect();
  }, [reportKey]);

  return (
    <div className="ticket-report-clamp">
      <div
        id={proseId}
        ref={proseRef}
        className="ticket-decision-prose"
        data-clamped={clamped ? "" : undefined}
        data-overflows={overflows ? "" : undefined}
        style={clamped ? { maxHeight: reportMaxHeight } : undefined}
        onFocus={onProseFocus}
      >
        {children}
      </div>
      {overflows && (
        <div className="ticket-report-toggle">
          <Button
            type="button"
            variant="ghost"
            size="quiet-disclosure"
            aria-expanded={expanded}
            aria-controls={proseId}
            onClick={() =>
              setExpandedKey((current) =>
                current === reportKey ? null : reportKey,
              )
            }
          >
            {expanded ? (
              <ChevronUp aria-hidden="true" />
            ) : (
              <ChevronDown aria-hidden="true" />
            )}
            {expanded ? "Show less" : "Show full report"}
          </Button>
        </div>
      )}
    </div>
  );
}

function ReportProse({
  source,
  select,
}: {
  source: string;
  select: (reference: string) => void;
}) {
  const split = splitReportLead(source);
  if (!split) return <MarkdownDocument source={source} select={select} />;
  return (
    <>
      <div className="ticket-report-lead">
        <MarkdownDocument source={split.lead} select={select} />
      </div>
      {split.rest && <MarkdownDocument source={split.rest} select={select} />}
    </>
  );
}

function TicketReport({
  ticketReference,
  review,
  changed = null,
  select,
  update,
  loading,
  failure,
  retry,
  newUpdate,
  onEvidence,
  reply,
}: {
  ticketReference: string;
  review: boolean;
  /** What changed after the check that brought the ticket here. */
  changed?: string | null;
  select: (reference: string) => void;
  update: LatestUpdate | null;
  loading: boolean;
  failure: FailureDescription | null;
  retry: () => void;
  newUpdate: boolean;
  onEvidence: () => void;
  reply: ReactNode;
}) {
  const full = useOpenTicket(
    "activityNote",
    update?.brief.truncated ? update.activity_id : undefined,
  );
  const completeBrief =
    full.value?.brief ??
    (update?.brief.truncated ? undefined : update?.brief.text);
  const reviewChecks = useMemo(
    () =>
      review && completeBrief ? reviewCheckSummary(completeBrief) : undefined,
    [review, completeBrief],
  );
  const source = reviewChecks?.summary ?? completeBrief ?? update?.brief.text;
  const editingHarness = useEditingHarness();
  const name =
    (update && updateAuthor(update)) ??
    (update?.origin || update?.updated_at !== update?.reported_at
      ? "Update"
      : "You");
  const state = changed
    ? "Changed after this check"
    : review
      ? "Ready for review"
      : "Latest update";
  // An update that opens with a question is waiting for you.
  const asks = !review && /^[^.!?\n]*\?/.test(source ?? "");
  const reviewWithoutReport = review && !update;
  const reportNotice = loading
    ? "Loading update…"
    : review
      ? "No report yet"
      : "No update yet";
  const proof = (
    <TicketReviewProof
      key={update?.activity_id ?? ticketReference}
      onEvidence={onEvidence}
      review={review}
      openChecks={[
        ...(changed ? [changed] : []),
        ...(reviewChecks?.checks ?? []),
      ]}
    />
  );
  return (
    <>
      <div className="ticket-decision-byline ticket-report-byline">
        {update && (
          <>
            {update.origin?.agent_id ? (
              <RecordAgentFace id={update.origin.agent_id} />
            ) : (
              <HarnessMark
                harness={editingHarness(name)}
                name={name}
                decorative
              />
            )}
            <span className="font-medium text-foreground">{name}</span>
            <Time value={update.reported_at} />
            {newUpdate && <NewUpdateDot />}
          </>
        )}
        <h3
          className={
            reviewWithoutReport
              ? "ticket-report-review-heading"
              : "ticket-report-state ms-auto"
          }
          data-asks={asks || Boolean(changed) || undefined}
        >
          {reviewWithoutReport || changed ? (
            <StatusDot tone="attention" {...(changed && { size: 6 })} />
          ) : review ? (
            <StatusIcon status="In review" decorative />
          ) : (
            update &&
            !failure && (
              <StatusDot tone={asks ? "attention" : "positive"} size={6} />
            )
          )}
          {state}
        </h3>
        {reviewWithoutReport && !failure && (
          <span className="ticket-report-state">{reportNotice}</span>
        )}
      </div>
      {failure && (
        <FailureState size="inline" failure={failure} onRetry={retry} />
      )}
      {update ? (
        <div className="ticket-decision-report">
          {source?.trim() && (
            <ReportClamp reportKey={`${ticketReference}:${update.activity_id}`}>
              <ReportProse source={source} select={select} />
            </ReportClamp>
          )}
          {full.failure && (
            <FailureState
              size="inline"
              failure={{
                ...full.failure,
                title: "Couldn't load the full report",
              }}
              onRetry={full.retry}
            />
          )}
        </div>
      ) : (
        !reviewWithoutReport &&
        !failure && <p className="ticket-decision-byline">{reportNotice}</p>
      )}
      {review ? (
        proof
      ) : (
        <div className="ticket-latest-actions">
          {proof}
          {reply}
        </div>
      )}
    </>
  );
}
