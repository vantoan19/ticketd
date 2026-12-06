import {
  useContext,
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { ArrowRight, Check, ListChecks, Undo2 } from "lucide-react";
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
import { TicketSendBackForm } from "./TicketSendBackForm";
import { DraftRecoveryGate } from "@/lib/draft-recovery-context";
import type {
  NextReview,
  TicketReviewDecision,
} from "./use-ticket-review-decision";
import { SourceLink } from "./SourceLink";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import { Card, CardFooter } from "@/components/ui/card";
import { Clamp } from "@/components/ui/disclosure";
import { FailureState } from "@/components/ui/failure-alert";
import { Time } from "@/components/ui/time";
import { StatusDot, type StatusDotTone } from "@/components/ui/status-dot";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useEditingHarness } from "@/features/chats/editing-harness";
import { MarkdownDocument } from "@/features/markdown/MarkdownDocument";
import { acceptanceSection, reviewCheckSummary } from "./acceptance-section";
import { withoutBom } from "./mention-passage";
import { useOpenTicket } from "./open-ticket";
import { AgentContext } from "./ticket-agent-context";
import { TicketAgentCard } from "./TicketAgentCard";
import {
  agentCardName,
  showsTrackedWork,
  type TicketAgentState,
} from "./ticket-agent-state";
import { DecisionCardContent } from "./decision-card-motion";
import { NewUpdateDot } from "./NewUpdateDot";
import { RecordOriginLine } from "./RecordOriginLine";
import { updateAuthor } from "./record-origin";
import { isNewUpdate } from "./ticket-seen-time";
import "./ticket-decision-card.css";

export type DecisionFocus = { element: Element | null; moved: boolean };

export function TicketDecisionCard({
  active,
  seenTime,
  onAcceptance,
  onEvidence,
  onOpenUpdate,
  onRepresentedUpdate,
  blockerCount,
  blockers,
  doneFallback,
  select,
  reviewDecision,
  decisionFocusRef,
}: {
  active: boolean;
  seenTime: number | null;
  onAcceptance: (offset: number) => void;
  onEvidence: () => void;
  onOpenUpdate: (id: string) => void;
  onRepresentedUpdate: (update: LatestUpdate | null) => void;
  blockerCount: number;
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
  const review = !ticket.trashed && ticket.status === "In review";
  const reviewReport = useOpenTicket("reviewReport", active && review);
  const update = reviewReport.value ?? latestReport;
  const {
    canMove,
    canSend,
    cancelSendBack,
    decision,
    draft,
    moveToDone,
    openSendBack,
    openHandoffChat,
    pending,
    replaceNextReview,
    reviewVisible,
    retryHandoff,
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
          onClick={() => onAcceptance(acceptance.start)}
        >
          <ListChecks aria-hidden="true" data-icon="inline-start" />
          Acceptance {acceptance.done} of {acceptance.total}
        </Button>
      )}
      {acceptance && acceptance.total > 0 && blockers && (
        <span aria-hidden="true">·</span>
      )}
      {blockers}
    </div>
  );
  const agentState =
    agent?.reference === reference &&
    (agent.openedWithCard || (agent.ready && showsTrackedWork(agent.state)))
      ? agent.state
      : null;
  const alongsideReview = review && agentState?.kind !== "request";
  const decided =
    !ticket.trashed &&
    ((ticket.status === "Done" && decision?.kind === "done") ||
      (ticket.status === "In progress" && decision?.kind === "sent back"));
  const writingBack = draft !== null;
  const resultShown = decided && agentState?.kind !== "request";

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
        "[role=dialog], [role=alertdialog], [role=menu], [role=listbox], [data-slot=popover-content]",
      )
    )
      return;
    if (canMove && matchesShortcut(event, "ticket-review-done")) {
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

  const latest =
    !ticket.trashed &&
    !review &&
    (ticket.status === "In progress" || agent?.dismissedWork) &&
    (agent?.reference !== reference || agent.ready);
  useLayoutEffect(() => {
    if (restoreWorkFocus.current && active && card.current) {
      restoreWorkFocus.current = false;
      card.current.focus({ preventScroll: true });
    }
  }, [active, agentState, latest]);
  let panel: ReactNode = null;
  const representedUpdate =
    !decided && (alongsideReview || (latest && !agentState)) ? update : null;
  useLayoutEffect(() => {
    onRepresentedUpdate(representedUpdate);
  }, [onRepresentedUpdate, representedUpdate]);
  const agentContent = agentState && (
    <TicketAgentCard
      state={agentState}
      reference={reference}
      active={active}
      compact={alongsideReview}
      report={
        (!alongsideReview && review) || agentState.kind === "interrupted"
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
  if (resultShown && decision) {
    panel = (
      <DecisionPanel state={decision.kind === "done" ? "Done" : "Sent back"}>
        <p className="ticket-decision-title">
          {decision.kind === "done" ? "Done · just now · by you" : "Sent back"}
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
        <NextReviewAction
          review={decision.nextReview}
          anchor={next}
          message={queueMessage}
          replaceNextReview={replaceNextReview}
          select={select}
        />
      </DecisionPanel>
    );
  } else if (agentState && !alongsideReview) {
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
        cardRef={card}
      >
        <TicketReport
          review={review}
          select={select}
          update={update}
          loading={latestUpdate.value === undefined && !latestUpdate.failure}
          failure={
            reviewReport.failure ??
            (reviewReport.value ? null : latestUpdate.failure)
          }
          retry={reviewReport.failure ? reviewReport.retry : latestUpdate.retry}
          newUpdate={update !== null && isNewUpdate(update, seenTime)}
          onEvidence={onEvidence}
        />
        {latest && (
          <DraftRecoveryGate>
            <TicketReply active={active} disabled={opening || blocked} />
          </DraftRecoveryGate>
        )}
        {review && draft && (
          <>
            {criteria}
            <TicketSendBackForm
              field={field}
              brief={draft.brief}
              sourceName={owner?.provider_name}
              pending={pending}
              disabled={!canSend}
              onChange={updateDraft}
              onSubmit={startSendBack}
              onCancel={() => {
                restoreSendFocus.current = true;
                cancelSendBack();
              }}
            />
          </>
        )}
        {review && !draft && (
          <CardFooter
            size="wide"
            leading={
              owner ? (
                <>
                  <Button asChild variant="ghost" size="compact">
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
                  variant="outline"
                  size="compact"
                  disabled={!canSend || pending}
                  onClick={openSendBack}
                  aria-keyshortcuts={ariaKeyShortcuts(
                    "ticket-review-send-back",
                  )}
                >
                  <Undo2 aria-hidden="true" data-icon="inline-start" />
                  Send back
                  <ButtonKeyHint>
                    {shortcutLabel("ticket-review-send-back")}
                  </ButtonKeyHint>
                </Button>
                {!owner && (
                  <Button
                    type="button"
                    size="compact"
                    variant={blockerCount ? "outline" : "default"}
                    disabled={!canMove}
                    busy={pending}
                    onClick={startMove}
                    aria-keyshortcuts={ariaKeyShortcuts("ticket-review-done")}
                  >
                    <Check aria-hidden="true" data-icon="inline-start" />
                    Move to Done
                    <ButtonKeyHint>
                      {shortcutLabel("ticket-review-done")}
                    </ButtonKeyHint>
                  </Button>
                )}
              </>
            }
          />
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
      {alongsideReview &&
        agentState &&
        (isCompactReviewWork(agentState) ? (
          <div
            className="ticket-review-work"
            role="region"
            aria-label={agentCardName(agentState)}
          >
            {agentContent}
          </div>
        ) : (
          <DecisionPanel
            state={agentCardName(agentState)}
            stateKey={agentState.kind}
            working={agentState.kind === "working"}
            secondary
          >
            {agentContent}
          </DecisionPanel>
        ))}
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
        <Button asChild variant="outline" size="compact" busy={busy}>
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
            <ArrowRight aria-hidden="true" />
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
  const chatId = status && "chat_id" in status ? status.chat_id : null;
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
              variant="outline"
              size="compact"
              onClick={() => onOpen(chatId)}
            >
              Open Chat
            </Button>
          )}
          {canRetry && (
            <Button
              variant="outline"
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

function isCompactReviewWork(state: TicketAgentState) {
  if (state.kind !== "working") return false;
  const tracked = state.agents.find((agent) => agent.work);
  if (!tracked?.work) return false;
  const others =
    state.agents.filter((agent) => agent.id !== tracked.id).length +
    (state.interrupted?.length ?? 0);
  return others === 0;
}

export function DecisionPanel({
  state,
  stateKey = state,
  working = false,
  secondary = false,
  variant = "well",
  cardRef,
  children,
}: {
  state: string;
  stateKey?: string;
  working?: boolean;
  secondary?: boolean;
  variant?: "summary" | "well";
  cardRef?: React.Ref<HTMLElement>;
  children: ReactNode;
}) {
  return (
    <Card asChild variant={variant}>
      <section
        className="ticket-decision-card"
        data-working={working ? "" : undefined}
        data-secondary={secondary ? "" : undefined}
        ref={cardRef}
        tabIndex={-1}
        aria-label={state}
      >
        <DecisionCardContent state={stateKey}>{children}</DecisionCardContent>
      </section>
    </Card>
  );
}

function TicketReport({
  review,
  select,
  update,
  loading,
  failure,
  retry,
  newUpdate,
  onEvidence,
}: {
  review: boolean;
  select: (reference: string) => void;
  update: LatestUpdate | null;
  loading: boolean;
  failure: FailureDescription | null;
  retry: () => void;
  newUpdate: boolean;
  onEvidence: () => void;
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
  const state = review ? "Ready for review" : "Latest update";
  const reviewWithoutReport = review && !update;
  const reportNotice = loading
    ? "Loading update…"
    : review
      ? "No report yet"
      : "No update yet";
  return (
    <>
      <div className="ticket-decision-byline ticket-report-byline">
        {update && (
          <>
            <HarnessMark
              harness={editingHarness(name)}
              name={name}
              decorative
            />
            <span className="text-foreground">{name}</span>
            <span aria-hidden="true">·</span>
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
        >
          {reviewWithoutReport && <StatusDot tone="attention" />}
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
            <Clamp key={update.activity_id} lines={4}>
              <MarkdownDocument source={source} select={select} />
            </Clamp>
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
      <TicketReviewProof
        onEvidence={onEvidence}
        review={review}
        openChecks={reviewChecks?.checks ?? []}
      />
    </>
  );
}
