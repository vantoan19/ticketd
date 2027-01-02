import { use, useContext, useEffect, useRef, useState } from "react";
import { statusWord } from "@/lib/statuses";
import {
  useStatusLine,
  type StatusLine,
} from "@/components/ui/use-status-line";
import { BridgeFailure } from "@/lib/api/bridge-failure";
import {
  ChatFeatureContext,
  useChatRequests,
} from "@/features/chats/chat-contexts";
import { client, type ReviewDelivery, type Ticket } from "@/lib/api/client";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  DraftRecoveryReadyContext,
  useDraftRecovery,
} from "@/lib/draft-recovery-context";
import { editingBlockedReason, useWorkspaceState } from "@/lib/workspace-state";
import { keepUnchanged, read, skip, useRead } from "@/lib/workspace-reads";
import { plural } from "@/lib/format";
import { useKnownTicket, useOpenTicket } from "./open-ticket";
import { useRequestedTicket } from "./ticket-agent-context";
import {
  outcomeDecisions,
  type StepDecision,
} from "@/lib/api/outcome-decisions";
import {
  reviewOutcomes,
  usesReviewOutcomes,
  workflowDecision,
} from "./ticket-outcomes";
import { externalSource } from "./ticket-source";
import {
  keepTicketUpdateDraft,
  readTicketUpdateDraft,
  type TicketUpdateDraft,
} from "./ticket-update-draft";

export type ReviewPrerequisite = Ticket["prerequisites"][number];

/** Shared unresolved prerequisite detection across Decision Card and Inbox Triage (`T-UB731`). */
export function unresolvedPrerequisiteBlockers(
  ticket: Pick<Ticket, "prerequisites"> | null | undefined,
): ReviewPrerequisite[] {
  return (ticket?.prerequisites ?? []).filter(
    (blocker) => !blocker.trashed && blocker.unresolved,
  );
}

/** Order unresolved blockers before resolved ones (excluding trashed blockers, matching TicketContextLine). */
export function orderPrerequisiteBlockers(
  ticket: Pick<Ticket, "prerequisites"> | null | undefined,
): ReviewPrerequisite[] {
  const visible = (ticket?.prerequisites ?? []).filter(
    (blocker) => !blocker.trashed,
  );
  return [
    ...visible.filter((blocker) => blocker.unresolved),
    ...visible.filter((blocker) => !blocker.unresolved),
  ];
}

export function openBlockersLabel(openBlockerCount: number): string {
  return `${plural(openBlockerCount, "blocker")} still open`;
}

export function completeTicketReview(
  reference: string,
  reviewNumber: number,
  requestId: string,
) {
  return client.changeTicket(
    reference,
    {
      status: "Done",
      expected_status: "In review",
      expected_status_history_number: reviewNumber,
    },
    requestId,
  );
}

/** The passed check of a review that no longer counts: something newer was linked. */
export function outdatedCheck(ticket: Ticket | null | undefined) {
  const check =
    ticket?.status === "In review" ? ticket.place?.check : undefined;
  return check?.passed && check.outdated ? check : null;
}

/**
 * The name of the way on from a review, and nothing when there is none: every
 * outcome leads elsewhere, or the check is outdated and Check again replaces it.
 * Every place that offers the move asks this.
 */
export function reviewMoveLabel(ticket: Ticket) {
  if (outdatedCheck(ticket)) return undefined;
  return usesReviewOutcomes(ticket)
    ? reviewOutcomes(ticket).onward?.name
    : "Move to Done";
}

export async function completeReviewOutcome(
  ticket: Ticket,
  reviewNumber: number,
  requestId: string,
) {
  if (outdatedCheck(ticket))
    throw new BridgeFailure("conflict", "Changed after this check.");
  if (!usesReviewOutcomes(ticket)) {
    return {
      ticket: await completeTicketReview(
        ticket.reference,
        reviewNumber,
        requestId,
      ),
      decisionId: undefined,
    };
  }
  if (
    ticket.status !== "In review" ||
    (ticket.status_history_number ?? 0) !== reviewNumber
  )
    throw new BridgeFailure("conflict", "The review changed.");
  const { onward } = reviewOutcomes(ticket);
  const action = onward && workflowDecision(ticket, onward);
  if (!action)
    throw new BridgeFailure(
      "conflict",
      "Open the ticket to choose an outcome.",
    );
  const result = await outcomeDecisions.decide(
    ticket.reference,
    action,
    requestId,
  );
  return { ticket: result.ticket, decisionId: result.decision_id };
}

export async function restoreReviewOutcome(
  reference: string,
  reviewNumber: number,
  requestId: string,
  decisionId?: string,
) {
  if (decisionId)
    return outcomeDecisions.undo(reference, decisionId, requestId);
  return client.changeTicket(
    reference,
    {
      status: "In review",
      expected_status: "Done",
      expected_status_history_number: reviewNumber,
    },
    requestId,
  );
}

type ReviewQueue = readonly Pick<Ticket, "reference" | "status">[];
export type ReadReviewQueue = (fresh?: boolean) => Promise<ReviewQueue>;

type ReviewSuggestion = {
  kind: "next";
  reference: string;
  successors: string[];
};
export type NextReview =
  | ReviewSuggestion
  | { kind: "empty"; staleReference?: string }
  | { kind: "unavailable" };

type ReviewDecision = (
  | { kind: "done"; label?: string | undefined }
  | {
      kind: "sent back";
      brief: string;
      destination: string;
      delivery: ReviewDelivery | undefined;
    }
) & {
  requestId: string;
  nextReview: NextReview;
  statusHistoryNumber: number | undefined;
};

type SendBackDraft = TicketUpdateDraft & {
  ticketId: string;
  reviewNumber: number;
};

function nextReviewFrom(
  references: string[],
  staleReference?: string,
): NextReview {
  const [reference, ...successors] = references;
  if (reference) return { kind: "next", reference, successors };
  return staleReference ? { kind: "empty", staleReference } : { kind: "empty" };
}

async function nextReviewAfter(
  reference: string,
  readReviewQueue: ReadReviewQueue | undefined,
): Promise<NextReview> {
  if (!readReviewQueue) return { kind: "unavailable" };
  try {
    const queue = await readReviewQueue();
    const slot = queue.findIndex((item) => item.reference === reference);
    return nextReviewFrom(
      [...queue.slice(slot + 1), ...queue.slice(0, Math.max(0, slot))]
        .filter(
          (item) => item.reference !== reference && item.status === "In review",
        )
        .map((item) => item.reference),
    );
  } catch {
    return { kind: "unavailable" };
  }
}

const sendBackDestinationRead = read({
  key: "send-back-destination",
  call: (reference: string) => client.sendBackDestination(reference),
  failure: "load the return status",
});

/** The ticket page owns the review while its card remounts from peek to full page. */
export function useTicketReviewDecision(
  active: boolean,
  readReviewQueue: ReadReviewQueue | undefined,
  inbox?: {
    line: StatusLine | undefined;
    reviewNumber: number | undefined;
    afterUndo: (restored: Ticket) => Promise<void> | undefined;
  },
) {
  const { record: ticket, opening, changed, retry } = useOpenTicket();
  const knownTicket = useKnownTicket();
  const { id, reference } = ticket;
  const reviewNumber = ticket.status_history_number ?? 0;
  const requestShowing = useRequestedTicket() === reference;
  const reviewVisible =
    !ticket.trashed &&
    ticket.status === "In review" &&
    !requestShowing &&
    (!inbox || inbox.reviewNumber === reviewNumber);
  const paneLine = useStatusLine();
  const line = inbox?.line ?? paneLine;
  const { requestChat } = useChatRequests();
  const blocked = editingBlockedReason(useWorkspaceState()) !== null;
  const recovery = useDraftRecovery();
  const recoveryReady = useContext(DraftRecoveryReadyContext);
  const [decision, setDecision] = useState<ReviewDecision | null>(null);
  const [draft, setDraft] = useState<SendBackDraft | null>(null);
  const configured = usesReviewOutcomes(ticket);
  const { onward, back } = reviewOutcomes(ticket);
  const sendAction = configured ? workflowDecision(ticket, back) : undefined;
  const moveAction =
    configured && onward ? workflowDecision(ticket, onward) : undefined;
  const choiceKey = sendAction && JSON.stringify(sendAction);
  const owner = externalSource(ticket);
  const outdated = outdatedCheck(ticket);
  const moveAllowed =
    !outdated &&
    (configured
      ? !!moveAction && (!owner || onward?.to.kind !== "Done")
      : !owner);
  const sendAllowed =
    !configured || (!!sendAction && (!owner || back?.to.kind !== "Done"));
  const legacyDestination = useRead(
    sendBackDestinationRead,
    reviewVisible && draft && !configured ? reference : skip,
  );
  const returnDestination = configured
    ? {
        value: back?.to.name ?? ticket.place?.returns_to?.name,
        failure: null,
        retry,
      }
    : legacyDestination;
  const delivery =
    decision?.kind === "sent back" ? decision.delivery : undefined;
  const deliveryKind = delivery?.status?.kind;
  const watchHandoff =
    active &&
    !delivery?.can_retry &&
    (deliveryKind === "queued" || deliveryKind === "sending")
      ? decision?.requestId
      : undefined;
  // Only a handoff on its way follows the Chats; the page is otherwise not
  // drawn again with each of their steps.
  const chatRevision = watchHandoff ? use(ChatFeatureContext).revision : 0;
  useEffect(() => {
    if (!watchHandoff) return;
    let current = true;
    let retryTimer: ReturnType<typeof setTimeout> | undefined;
    const requestId = watchHandoff;
    async function readStatus(mayRetry: boolean) {
      try {
        const delivery = await client.reviewHandoffStatus(reference, requestId);
        if (current)
          setDecision((prior) =>
            prior?.kind === "sent back" && prior.requestId === requestId
              ? keepUnchanged(prior, { ...prior, delivery })
              : prior,
          );
      } catch {
        if (current && mayRetry) {
          retryTimer = setTimeout(() => void readStatus(false), 500);
        }
      }
    }
    void readStatus(true);
    return () => {
      current = false;
      clearTimeout(retryTimer);
    };
  }, [chatRevision, reference, watchHandoff]);

  function openHandoffChat(chatId: string) {
    requestChat({ kind: "open", chatId, retention: "active", from: reference });
  }

  async function retryHandoff() {
    if (decision?.kind !== "sent back" || !decision.delivery?.can_retry) return;
    const request = decision.requestId;
    try {
      const delivery = await client.retryReviewHandoff(reference, request);
      setDecision((prior) =>
        prior?.kind === "sent back" && prior.requestId === request
          ? { ...prior, delivery }
          : prior,
      );
    } catch (reason) {
      const failure = describeFailure(reason, "notify the Chat");
      setDecision((prior) =>
        prior?.kind === "sent back" && prior.requestId === request
          ? {
              ...prior,
              delivery: {
                status: prior.delivery?.status ?? null,
                problem: failure.sentence,
                can_retry: true,
              },
            }
          : prior,
      );
    }
  }

  // The status-line action can outlive the form and a failed draft save.
  const latestDraft = useRef<SendBackDraft | null>(null);
  const [pending, setPending] = useState(false);
  const moving = useRef(false);
  const canSend =
    reviewVisible && sendAllowed && !blocked && !opening && recoveryReady;
  const canMove =
    reviewVisible && moveAllowed && !blocked && !opening && !draft;
  if (
    decision &&
    (!active ||
      (ticket.status === "In review" &&
        decision.statusHistoryNumber !== ticket.status_history_number))
  ) {
    setDecision(null);
  }
  if (
    draft &&
    (!active ||
      draft.ticketId !== id ||
      !reviewVisible ||
      (!configured && draft.reviewNumber !== reviewNumber))
  )
    setDraft(null);

  async function replaceNextReview(
    stale: ReviewSuggestion,
    accept: () => boolean,
  ) {
    const queue = await readReviewQueue?.(true);
    if (!queue) throw new Error("Review queue unavailable");
    const eligible = new Set(
      queue
        .filter(
          (item) => item.status === "In review" && item.reference !== reference,
        )
        .map((item) => item.reference),
    );
    // The decision removed its row. Continue from the original position when
    // possible, then consider tickets that entered the queue since the decision.
    const originalOrder = [stale.reference, ...stale.successors].filter(
      (item) => eligible.delete(item),
    );
    const nextReview = nextReviewFrom(
      [...originalOrder, ...eligible],
      stale.reference,
    );
    if (accept()) {
      setDecision((current) =>
        current?.nextReview === stale ? { ...current, nextReview } : current,
      );
    }
  }

  function showDraft(note: SendBackDraft) {
    latestDraft.current = note;
    setDraft(note);
  }

  function openSendBack() {
    if (!canSend || moving.current) return;
    const saved =
      latestDraft.current?.ticketId === id
        ? latestDraft.current
        : readTicketUpdateDraft(recovery, id, "send-back");
    showDraft({
      ticketId: id,
      brief: saved?.brief ?? "",
      requestId:
        saved?.reviewNumber === reviewNumber && saved?.choiceKey === choiceKey
          ? saved.requestId
          : null,
      choiceKey: saved?.choiceKey ?? choiceKey,
      reviewNumber,
    });
  }

  function updateDraft(brief: string) {
    if (moving.current) return;
    const nextDraft = {
      ticketId: id,
      brief,
      requestId:
        brief.trim() === draft?.brief.trim() && draft.choiceKey === choiceKey
          ? draft.requestId
          : null,
      ...(draft?.choiceKey && { choiceKey: draft.choiceKey }),
      reviewNumber,
    };
    showDraft(nextDraft);
    void keepTicketUpdateDraft(
      recovery,
      id,
      "send-back",
      brief ? nextDraft : null,
    ).catch(() => {});
  }

  function sendBack() {
    if (
      !canSend ||
      !returnDestination.value ||
      moving.current ||
      !draft?.brief.trim()
    )
      return;
    void startDecision(
      {
        brief: draft.brief,
        requestId: draft.choiceKey === choiceKey ? draft.requestId : null,
      },
      sendAction,
    );
  }

  function moveToDone() {
    if (!canMove || moving.current) return;
    void startDecision(undefined, moveAction);
  }

  function startDecision(
    originalSend?: { brief: string; requestId: string | null },
    action?: StepDecision,
  ) {
    const request = originalSend?.requestId ?? crypto.randomUUID();
    const undoRequest = crypto.randomUUID();
    let queueRead: Promise<NextReview> | undefined;
    let submitted = Boolean(originalSend?.requestId);

    async function decide(send = originalSend) {
      if (moving.current) return;
      moving.current = true;
      setPending(true);
      let retainingNote = Boolean(send);
      try {
        if (send) {
          const submission = {
            ticketId: id,
            brief: send.brief,
            requestId: request,
            reviewNumber,
            ...(choiceKey && { choiceKey }),
          };
          latestDraft.current = submission;
          setDraft((current) =>
            current?.ticketId === id &&
            current.reviewNumber === reviewNumber &&
            current.brief === send.brief
              ? submission
              : current,
          );
          // Retain the exact request before sending so a lost reply can be replayed.
          await recovery.flush();
          await keepTicketUpdateDraft(recovery, id, "send-back", submission);
          retainingNote = false;
        }
        // Keep the queue through a retry: the first write may have succeeded and removed its row.
        queueRead ??= nextReviewAfter(reference, readReviewQueue);
        const nextReview = await queueRead;
        if (nextReview.kind === "unavailable") queueRead = undefined;
        const mayReplay = submitted;
        submitted = true;
        const outcome = action
          ? await outcomeDecisions.decide(
              reference,
              action,
              request,
              send?.brief.trim(),
            )
          : undefined;
        const sent =
          send && !action
            ? await client.sendBack(
                reference,
                send.brief.trim(),
                request,
                reviewNumber,
              )
            : undefined;
        let updated =
          outcome?.ticket ??
          sent?.ticket ??
          (await completeTicketReview(reference, reviewNumber, request));
        if (mayReplay) {
          // An identical retry can return an earlier receipt after the ticket
          // moves on. Confirm that receipt before showing it as the outcome.
          const current = await client.showTicket(reference);
          if (
            current.trashed ||
            current.id !== updated.id ||
            current.status !== updated.status ||
            current.place?.visit?.id !== updated.place?.visit?.id ||
            current.status_history_number !== updated.status_history_number
          )
            throw new BridgeFailure("conflict", "The ticket has moved on.");
          updated = current;
        }
        if (send) {
          const saved = readTicketUpdateDraft(recovery, id, "send-back");
          if (
            saved?.requestId === request &&
            saved.reviewNumber === reviewNumber &&
            saved.brief === send.brief
          ) {
            void keepTicketUpdateDraft(recovery, id, "send-back", null).catch(
              () => {},
            );
            if (latestDraft.current?.ticketId === id)
              latestDraft.current = null;
            setDraft((current) => (current?.ticketId === id ? null : current));
          }
        }
        const completionNumber = updated.status_history_number;
        const receipt = {
          requestId: request,
          nextReview,
          statusHistoryNumber: completionNumber,
        };
        setDecision(
          send
            ? {
                kind: "sent back",
                brief: send.brief.trim(),
                destination: statusWord(updated),
                delivery: outcome?.delivery ?? sent?.delivery,
                ...receipt,
              }
            : {
                kind: "done",
                label: action ? onward?.name : undefined,
                ...receipt,
              },
        );
        const undo = outcome
          ? async () => ({
              ticket: await outcomeDecisions.undo(
                reference,
                outcome.decision_id,
                undoRequest,
              ),
              notifiedChat: undefined,
              deliveryUnconfirmed: false,
            })
          : send
            ? () => client.undoSendBack(reference, request, undoRequest)
            : completionNumber === undefined
              ? undefined
              : async () => ({
                  ticket: await client.changeTicket(
                    reference,
                    {
                      status: "In review",
                      expected_status: "Done",
                      expected_status_history_number: completionNumber,
                    },
                    undoRequest,
                  ),
                  notifiedChat: undefined,
                  deliveryUnconfirmed: false,
                });
        line.show({
          message: send
            ? `Asked for a change on ${reference} · ${statusWord(updated)}`
            : `Moved ${reference} to ${statusWord(updated)}`,
          ...(undo && {
            undo: async () => {
              const {
                ticket: restored,
                notifiedChat,
                deliveryUnconfirmed,
              } = await undo();
              setDecision((current) =>
                current?.requestId === request ? null : current,
              );
              // The restored review can already have been decided again while
              // this reply was in flight. Refresh without refilling its old copy.
              const current = knownTicket(reference);
              const movedOn =
                current === null ||
                (current?.status_history_number ?? 0) >
                  (restored.status_history_number ?? 0);
              await changed(movedOn ? undefined : restored);
              if (notifiedChat) {
                line.show({
                  message: `Restored ${reference} to ${statusWord(restored)}. The Chat may already have received the feedback.`,
                  action: {
                    label: "Open Chat",
                    run: () => openHandoffChat(notifiedChat),
                  },
                });
              } else if (deliveryUnconfirmed) {
                line.show({
                  message: `Restored ${reference} to ${statusWord(restored)}. Chat delivery could not be confirmed.`,
                });
              }
              if (!movedOn && inbox) {
                async function restoreInbox() {
                  try {
                    await inbox?.afterUndo(restored);
                  } catch (reason) {
                    const failure = describeFailure(
                      reason,
                      `show ${reference} under Needs you again`,
                    );
                    line.show({
                      tone: "error",
                      message: `${failure.title}. ${failure.sentence}`,
                      details: failure.details,
                      ...(failure.action === "retry" && {
                        action: { label: "Retry", run: restoreInbox },
                      }),
                    });
                  }
                }
                await restoreInbox();
              }
            },
          }),
        });
        await changed(updated);
      } catch (reason) {
        const failure = describeFailure(
          reason,
          retainingNote
            ? "save the Ask for a change note"
            : send
              ? `ask for a change on ${reference}`
              : `move ${reference} to Done`,
        );
        const stale =
          failure.code === "conflict" || failure.code === "review_changed";
        if (stale) await retry();
        line.show({
          tone: "error",
          message: retainingNote
            ? `${failure.title}. The note is still available in Ask for a change.`
            : `${failure.title}. ${failure.sentence}`,
          details: failure.details,
          ...(failure.action === "retry" &&
            (!action || !stale) && {
              action: { label: "Retry", run: retryDecision },
            }),
        });
      } finally {
        moving.current = false;
        setPending(false);
      }
    }

    function retryDecision() {
      if (!originalSend) return decide();
      const current = latestDraft.current;
      if (
        current?.ticketId !== id ||
        current.reviewNumber !== reviewNumber ||
        !current.brief.trim()
      ) {
        line.show({
          tone: "error",
          message:
            "Open Ask for a change to review the saved note before sending.",
        });
        return;
      }
      if (
        current.requestId === request &&
        current.brief.trim() === originalSend.brief.trim()
      )
        return decide({ ...originalSend, brief: current.brief });
      return startDecision(
        {
          brief: current.brief,
          requestId: current.requestId,
        },
        action,
      );
    }

    return decide();
  }

  return {
    reviewVisible,
    moveLabel: reviewMoveLabel(ticket),
    outdated,
    sendLabel: configured
      ? (back?.name ?? "Ask for a change")
      : "Ask for a change",
    moveInstead: onward?.instead ? onward.to.name : undefined,
    sendInstead: back?.instead ?? false,
    sendChanged:
      configured && !!draft?.choiceKey && draft.choiceKey !== choiceKey,
    hasReviewDecision: reviewVisible || decision?.kind === "sent back",
    decision:
      decision?.statusHistoryNumber === ticket.status_history_number ||
      (decision?.kind === "sent back" &&
        (ticket.status !== "In review" || configured))
        ? decision
        : null,
    returnDestination,
    draft,
    pending,
    canMove,
    canSend,
    openSendBack,
    updateDraft,
    sendBack,
    moveToDone,
    replaceNextReview,
    openHandoffChat,
    retryHandoff,
    cancelSendBack: () => setDraft(null),
  };
}

export type TicketReviewDecision = ReturnType<typeof useTicketReviewDecision>;
