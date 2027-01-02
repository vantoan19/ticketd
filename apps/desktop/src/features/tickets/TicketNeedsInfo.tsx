import { useContext, useRef, useState } from "react";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import { Card, CardFooter } from "@/components/ui/card";
import { FailureCaption } from "@/components/ui/failure-alert";
import { StatusDot } from "@/components/ui/status-dot";
import { Textarea } from "@/components/ui/textarea";
import { Time } from "@/components/ui/time";
import { useStatusLine } from "@/components/ui/use-status-line";
import { client, type Ticket } from "@/lib/api/client";
import { BridgeFailure } from "@/lib/api/bridge-failure";
import { outcomeDecisions } from "@/lib/api/outcome-decisions";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import type { LatestUpdate } from "@/lib/api/progress";
import {
  DraftRecoveryReadyContext,
  useDraftRecovery,
} from "@/lib/draft-recovery-context";
import {
  ariaKeyShortcuts,
  matchesShortcut,
  shortcutLabel,
} from "@/lib/shortcuts";
import { statusWord } from "@/lib/statuses";
import { editingBlockedReason, useWorkspaceState } from "@/lib/workspace-state";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useEditingHarness } from "@/features/chats/editing-harness";
import { MarkdownDocument } from "@/features/markdown/MarkdownDocument";
import { RecordAgentFace } from "@/features/agents/RecordAgentFace";
import { useOpenTicket } from "./open-ticket";
import { workflowDecision } from "./ticket-outcomes";
import {
  keepTicketUpdateDraft,
  readTicketUpdateDraft,
  type TicketUpdateDraft,
} from "./ticket-update-draft";
import { updateAuthor } from "./record-origin";

async function clientTicketAfterRetry(saved: Ticket) {
  const current = await client.showTicket(saved.reference);
  if (
    current.id !== saved.id ||
    current.trashed ||
    current.place?.visit?.id !== saved.place?.visit?.id ||
    current.status_history_number !== saved.status_history_number
  )
    throw new BridgeFailure("conflict", "The ticket has moved on.");
  return current;
}

const submitShortcut = "ticket-review-send-back-submit";

export function TicketNeedsInfo({
  report,
  select,
}: {
  report: LatestUpdate | null;
  select: (reference: string) => void;
}) {
  const { record: ticket, changed, opening, retry } = useOpenTicket();
  const line = useStatusLine();
  const recovery = useDraftRecovery();
  const recoveryReady = useContext(DraftRecoveryReadyContext);
  const blocked = editingBlockedReason(useWorkspaceState()) !== null;
  const target = ticket.place?.returns_to;
  const decision = target ? workflowDecision(ticket, undefined) : undefined;
  const choiceKey = decision && JSON.stringify(decision);
  const [local, setLocal] = useState<TicketUpdateDraft | null>(null);
  const [pending, setPending] = useState(false);
  const sending = useRef(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const draft =
    local ??
    (recoveryReady
      ? readTicketUpdateDraft(recovery, ticket.id, "answer")
      : null);
  const words = draft?.brief ?? "";
  const pause = ticket.place?.last_decision;
  const questionId = pause?.kind === "paused" ? pause.activity_id : undefined;
  const sameReport = !questionId || report?.activity_id === questionId;
  const previous = useOpenTicket(
    "activityNote",
    questionId ?? (report?.brief.truncated ? report.activity_id : undefined),
  );
  const question =
    previous.value?.brief ?? (sameReport ? report?.brief.text : undefined);
  const editingHarness = useEditingHarness();
  const questionAuthor = previous.value ?? (sameReport ? report : null);
  const author = questionAuthor
    ? (updateAuthor(questionAuthor) ?? "You")
    : null;
  // An Agent that asked goes on with the answer at the step it returns to.
  const asker =
    author && author !== "You" && !ticket.place?.returns_instead
      ? author
      : null;
  const ready = Boolean(decision && recoveryReady && !blocked && !opening);
  const updatedReturn = !!draft?.choiceKey && draft.choiceKey !== choiceKey;

  function write(brief: string) {
    const next = {
      brief,
      requestId: null,
      ...((draft?.choiceKey ?? choiceKey)
        ? { choiceKey: draft?.choiceKey ?? choiceKey }
        : {}),
    };
    setLocal(next);
    void keepTicketUpdateDraft(
      recovery,
      ticket.id,
      "answer",
      brief ? next : null,
    ).catch(() => {});
  }

  async function submit() {
    if (!decision || !ready || !words.trim() || sending.current) return;
    sending.current = true;
    const requestId =
      draft?.choiceKey === choiceKey && draft?.requestId
        ? draft.requestId
        : crypto.randomUUID();
    setPending(true);
    setFailure(null);
    try {
      const submission = { brief: words, requestId, choiceKey };
      setLocal(submission);
      await recovery.flush();
      await keepTicketUpdateDraft(recovery, ticket.id, "answer", submission);
      const result = await outcomeDecisions.decide(
        ticket.reference,
        decision,
        requestId,
        words.trim(),
      );
      const saved = draft?.requestId
        ? await clientTicketAfterRetry(result.ticket)
        : result.ticket;
      void keepTicketUpdateDraft(recovery, ticket.id, "answer", null).catch(
        () => {},
      );
      setLocal(null);
      const undo = crypto.randomUUID();
      line.show({
        message: `Answered ${ticket.reference} · ${statusWord(saved)}`,
        undo: async () =>
          changed(
            await outcomeDecisions.undo(
              ticket.reference,
              result.decision_id,
              undo,
            ),
          ),
      });
      await changed(saved);
    } catch (reason) {
      const problem = describeFailure(reason, "send your answer");
      setFailure(problem);
      if (problem.code === "conflict" || problem.code === "review_changed")
        await retry();
    } finally {
      sending.current = false;
      setPending(false);
    }
  }

  return (
    <Card asChild variant="summary">
      <section
        className="ticket-decision-card"
        aria-label="Waits for your answer"
      >
        <div className="ticket-decision-sheet">
          <div className="ticket-decision-byline ticket-report-byline">
            {questionAuthor && author && (
              <>
                {questionAuthor.origin?.agent_id ? (
                  <RecordAgentFace id={questionAuthor.origin.agent_id} />
                ) : (
                  <HarnessMark
                    harness={editingHarness(author)}
                    name={author}
                    decorative
                  />
                )}
                <span className="font-medium text-foreground">{author}</span>
                <Time value={questionAuthor.reported_at} />
              </>
            )}
            <h3 className="ticket-report-state ms-auto" data-asks>
              <StatusDot tone="attention" />
              Waits for your answer
            </h3>
          </div>
          {question?.trim() && (
            <div className="ticket-decision-report">
              <MarkdownDocument source={question} select={select} />
            </div>
          )}
        </div>
        <div className="ticket-decision-lip">
          {decision && target ? (
            <form
              aria-label="Answer the question"
              className="ticket-review-form"
              onSubmit={(event) => {
                event.preventDefault();
                void submit();
              }}
              onKeyDown={(event) => {
                if (
                  !event.nativeEvent.isComposing &&
                  matchesShortcut(event, submitShortcut)
                ) {
                  event.preventDefault();
                  event.stopPropagation();
                  void submit();
                }
              }}
            >
              <Textarea
                aria-label="Your answer"
                placeholder="Your answer"
                rows={2}
                value={words}
                disabled={!ready}
                readOnly={pending}
                onChange={(event) => write(event.currentTarget.value)}
              />
              {(updatedReturn || ticket.place?.returns_instead) && (
                <p className="ticket-decision-byline" role="status">
                  {updatedReturn
                    ? "The return step changed. Review where your answer goes."
                    : "The original step is no longer available."}
                </p>
              )}
              {failure && <FailureCaption failure={failure} showSentence />}
              <CardFooter
                size="tray"
                leading={
                  <span className="ticket-decision-byline">
                    {ticket.place?.returns_instead
                      ? `Goes to ${target.name} instead`
                      : `Goes back to ${target.name}`}
                    {asker && `, where ${asker} goes on`}
                  </span>
                }
                trailing={
                  <Button
                    type="submit"
                    size="compact"
                    busy={pending}
                    disabled={!words.trim() || pending || !ready}
                    aria-keyshortcuts={ariaKeyShortcuts(submitShortcut)}
                  >
                    Answer{" "}
                    <ButtonKeyHint>
                      {shortcutLabel(submitShortcut)}
                    </ButtonKeyHint>
                  </Button>
                }
              />
            </form>
          ) : (
            <p className="ticket-decision-byline" role="status">
              Waiting for the return step to sync.
            </p>
          )}
        </div>
      </section>
    </Card>
  );
}
