import { useState, type Dispatch, type SetStateAction } from "react";
import { ContextMenuItem } from "@/components/ui/context-menu";
import { Button } from "@/components/ui/button";
import { useStatusLine } from "@/components/ui/use-status-line";
import { InboxReviewPreview } from "@/features/tickets/InboxReviewPreview";
import {
  completeReviewOutcome,
  restoreReviewOutcome,
  reviewMoveLabel,
} from "@/features/tickets/use-ticket-review-decision";
import { browserClient } from "@/lib/api/browser";
import { outcomeDecisions } from "@/lib/api/outcome-decisions";
import {
  reviewOutcomes,
  usesReviewOutcomes,
  workflowDecision,
} from "@/features/tickets/ticket-outcomes";
import { client, type Ticket } from "@/lib/api/client";
import { describeFailure } from "@/lib/api/describe-failure";
import type { Entry } from "@/lib/api/inbox";
import { todayClient } from "@/lib/api/today";
import { statusWord } from "@/lib/statuses";
import { read, useRead, useWrote } from "@/lib/workspace-reads";
import type { TodayOperation } from "./TodayAttention";

const reviewTicket = read({
  key: "today-review-ticket",
  call: (reference: string) => client.showTicket(reference),
  failure: "read the ticket",
});

const closesAtSource = (ticket: Ticket) =>
  ticket.source?.ownership === "external" &&
  !ticket.source.closure_unrecognized;

export function TodayReviewAttention({
  menuAsk,
  requestChange,
  entries,
  history,
  fallback,
  disabled,
  failures,
  setFailures,
  openTicket,
  perform,
}: {
  menuAsk?: () => void;
  requestChange?: number | undefined;
  entries: readonly Entry[];
  history?: ReadonlyMap<string, number> | undefined;
  fallback?: string | null | undefined;
  disabled: boolean;
  failures: ReadonlyMap<number, string>;
  setFailures: Dispatch<SetStateAction<Map<number, string>>>;
  openTicket?: ((reference: string) => void) | undefined;
  perform: (operation: TodayOperation) => void;
}) {
  const [showAll, setShowAll] = useState(false);
  const wrote = useWrote();

  function complete(items: readonly Entry[], shown?: Ticket) {
    const attempts = items.map((entry) => ({
      entry,
      reviewNumber: history?.get(entry.reference),
      request: crypto.randomUUID(),
      undo: crypto.randomUUID(),
    }));
    const moved = new Map<
      number,
      Awaited<ReturnType<typeof completeReviewOutcome>>
    >();
    perform({
      message: "Moved to Done",
      send: async () => {
        const failed = new Map<number, string>();
        for (const { entry, reviewNumber, request } of attempts) {
          try {
            if (reviewNumber === undefined)
              throw new Error("The review changed.");
            const current = shown ?? (await client.showTicket(entry.reference));
            if (closesAtSource(current))
              throw new Error(
                `Open ${entry.reference} at its source to close it.`,
              );
            moved.set(
              entry.id,
              await completeReviewOutcome(current, reviewNumber, request),
            );
          } catch (reason) {
            const failure = describeFailure(
              reason,
              `move ${entry.reference} to Done`,
            );
            failed.set(entry.id, `${failure.title}. ${failure.sentence}`);
          }
        }
        setFailures((current) => {
          const next = new Map(current);
          for (const { entry } of attempts) next.delete(entry.id);
          for (const [id, failure] of failed) next.set(id, failure);
          return next;
        });
        if (!moved.size && failed.size)
          throw new Error([...failed.values()][0]);
        await wrote({
          ticket: [...moved.values()].map(({ ticket }) => ticket),
        });
      },
      outcome: () => {
        const status = [
          ...new Set(
            [...moved.values()].map(({ ticket }) => statusWord(ticket)),
          ),
        ].join(", ");
        return moved.size > 1
          ? `Moved ${moved.size} tickets to ${status}`
          : `Moved to ${status}`;
      },
      undo: async () => {
        const restored = await Promise.allSettled(
          attempts.map(async ({ entry, undo }) => {
            const completed = moved.get(entry.id);
            if (!completed) return;
            const number = completed.ticket.status_history_number;
            if (number === undefined)
              throw new Error("The review could not be restored safely.");
            return restoreReviewOutcome(
              entry.reference,
              number,
              undo,
              completed.decisionId,
            );
          }),
        );
        await wrote({
          ticket: restored.flatMap((result) =>
            result.status === "fulfilled" && result.value ? [result.value] : [],
          ),
        });
        const failed = restored.find((result) => result.status === "rejected");
        if (failed) throw failed.reason;
      },
    });
  }

  if (menuAsk && entries.length > 1)
    return (
      <ContextMenuItem disabled={disabled} onSelect={() => complete(entries)}>
        Move all {entries.length} to Done
      </ContextMenuItem>
    );

  const shown = showAll || entries.length <= 8 ? entries : entries.slice(0, 5);
  return (
    <div className={menuAsk ? "contents" : "space-y-2"}>
      {shown.map((entry) => (
        <TodayReviewTicket
          key={entry.review_cycle?.id ?? entry.id}
          entry={entry}
          menuAsk={menuAsk}
          requestChange={requestChange}
          reviewNumber={history?.get(entry.reference)}
          fallback={entries.length === 1 ? fallback : undefined}
          disabled={disabled}
          error={failures.get(entry.id)}
          openTicket={() => openTicket?.(entry.reference)}
          complete={(ticket) => complete([entry], ticket)}
          perform={perform}
        />
      ))}
      {entries.length > shown.length && (
        <Button
          type="button"
          size="sm"
          variant="ghost"
          onClick={() => setShowAll(true)}
        >
          Show {entries.length - shown.length} more
        </Button>
      )}
      {entries.length > 1 && (
        <Button
          type="button"
          size="sm"
          disabled={disabled}
          onClick={() => complete(entries)}
        >
          Move all to Done
        </Button>
      )}
    </div>
  );
}

function TodayReviewTicket({
  menuAsk,
  requestChange,
  entry,
  reviewNumber,
  fallback,
  disabled,
  error,
  openTicket,
  complete,
  perform,
}: {
  menuAsk: (() => void) | undefined;
  requestChange: number | undefined;
  entry: Entry;
  reviewNumber: number | undefined;
  fallback?: string | null | undefined;
  disabled: boolean;
  error?: string | undefined;
  openTicket: () => void;
  complete: (ticket: Ticket) => void;
  perform: (operation: TodayOperation) => void;
}) {
  const ticket = useRead(reviewTicket, entry.reference);
  const [writing, setWriting] = useState(Boolean(requestChange));
  const [requested, setRequested] = useState(requestChange);
  if (requested !== requestChange) {
    setRequested(requestChange);
    if (requestChange) setWriting(true);
  }
  const [brief, setBrief] = useState("");
  const wrote = useWrote();
  const line = useStatusLine();
  const configured = ticket.value && usesReviewOutcomes(ticket.value);
  const outcomes = ticket.value ? reviewOutcomes(ticket.value) : undefined;
  const forward = ticket.value ? reviewMoveLabel(ticket.value) : "Move to Done";
  const back = configured
    ? (outcomes?.back?.name ?? "Ask for a change")
    : "Ask for a change";
  const reviewAction =
    configured && ticket.value
      ? workflowDecision(ticket.value, outcomes?.back)
      : undefined;
  const destination = configured
    ? (outcomes?.back?.to.name ?? ticket.value?.place?.returns_to?.name)
    : undefined;
  const choiceKey = reviewAction && JSON.stringify(reviewAction);
  const [shownChoice, setShownChoice] = useState(choiceKey);
  const finishReview = () => {
    if (ticket.value) complete(ticket.value);
  };
  const source = ticket.value?.source;
  const external = source && ticket.value && closesAtSource(ticket.value);
  const blocked =
    disabled ||
    !ticket.value ||
    ticket.value.trashed ||
    reviewNumber === undefined;

  // A status of your own that is no review has no answers here: open the ticket.
  if (entry.to_value !== "In review")
    return menuAsk ? null : (
      <section
        aria-label={entry.title}
        className="rounded-md border border-border p-3"
      >
        <InboxReviewPreview
          entry={entry}
          reviewNumber={reviewNumber}
          fallback={fallback}
          onOpen={openTicket}
          onDismiss={undefined}
          blocked={disabled}
        />
      </section>
    );

  if (menuAsk)
    return external ? (
      <ContextMenuItem
        onSelect={() =>
          perform({ send: () => browserClient.openExternalUrl(source.url) })
        }
      >
        Open on {source.provider_name}
      </ContextMenuItem>
    ) : (
      <>
        {forward && (
          <ContextMenuItem disabled={blocked} onSelect={finishReview}>
            {forward}
          </ContextMenuItem>
        )}
        <ContextMenuItem disabled={blocked} onSelect={menuAsk}>
          {back}
        </ContextMenuItem>
      </>
    );

  function ask() {
    const note = brief.trim();
    if (
      blocked ||
      !note ||
      reviewNumber === undefined ||
      (configured && !reviewAction)
    )
      return;
    const number = reviewNumber;
    const request = crypto.randomUUID();
    const todoRequest = crypto.randomUUID();
    const undoRequest = crypto.randomUUID();
    let decisionId: string | undefined;
    let todoAdded = false;
    let message = "Asked for a change";
    perform({
      message,
      delayed: true,
      send: async () => {
        const sent = reviewAction
          ? await outcomeDecisions.decide(
              entry.reference,
              reviewAction,
              request,
              note,
            )
          : await client.sendBack(entry.reference, note, request, number);
        if ("decision_id" in sent) decisionId = sent.decision_id;
        const delivery = sent.delivery?.status;
        if (delivery?.kind === "unavailable" || !delivery) {
          const changed = await todayClient.write(
            {
              operation: "add",
              target: { type: "record", kind: "ticket", id: sent.ticket.id },
            },
            todoRequest,
          );
          todoAdded = !changed.previous_todo;
          message = `Your words are on ${entry.reference}. It’s on your to-dos`;
        } else {
          message = `${entry.editing_agent ?? "The Chat"} is changing it`;
        }
        setWriting(false);
        setBrief("");
        await wrote({ ticket: sent.ticket });
      },
      outcome: () => message,
      undo: async () => {
        const { ticket, notifiedChat, deliveryUnconfirmed } = decisionId
          ? {
              ticket: await outcomeDecisions.undo(
                entry.reference,
                decisionId,
                undoRequest,
              ),
              notifiedChat: undefined,
              deliveryUnconfirmed: false,
            }
          : await client.undoSendBack(entry.reference, request, undoRequest);
        if (todoAdded)
          await todayClient.write({
            operation: "undo",
            request_id: todoRequest,
          });
        await wrote({ ticket });
        if (notifiedChat || deliveryUnconfirmed)
          line.show({
            message: "Review restored. The Chat may already have your note.",
          });
      },
    });
  }

  return (
    <section
      aria-label={entry.title}
      className="rounded-md border border-border p-3"
    >
      <InboxReviewPreview
        entry={entry}
        reviewNumber={reviewNumber}
        fallback={fallback}
        onOpen={openTicket}
        onDismiss={undefined}
        showEvidenceWithoutPicture
        blocked={blocked}
      />
      <div className="mt-2 flex flex-wrap gap-2">
        {external ? (
          <Button
            type="button"
            size="sm"
            onClick={() =>
              perform({
                send: () => browserClient.openExternalUrl(source.url),
              })
            }
          >
            Open on {source.provider_name}
          </Button>
        ) : (
          <>
            {forward && (
              <Button
                type="button"
                size="sm"
                disabled={blocked}
                onClick={finishReview}
              >
                {forward}
              </Button>
            )}
            <Button
              type="button"
              size="sm"
              variant="outline"
              aria-expanded={writing}
              disabled={blocked || (!!configured && !reviewAction)}
              onClick={() => {
                setShownChoice(choiceKey);
                setWriting((current) => !current);
              }}
            >
              {back}
            </Button>
          </>
        )}
      </div>
      {writing && (
        <form
          className="mt-2 flex flex-wrap items-end gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            ask();
          }}
        >
          <textarea
            className="min-w-40 flex-1 rounded-md border border-border bg-transparent p-2 text-sm"
            aria-label="What should change?"
            placeholder="What should change?"
            rows={3}
            disabled={blocked}
            value={brief}
            onChange={(event) => setBrief(event.target.value)}
          />
          {destination && (
            <span className="text-xs text-muted-foreground">
              Moves the ticket to {destination}
            </span>
          )}
          {shownChoice && shownChoice !== choiceKey && (
            <p role="status" className="text-xs text-muted-foreground">
              The outcome changed. Review where it leads before sending.
            </p>
          )}
          <Button
            type="submit"
            size="sm"
            disabled={
              blocked || !brief.trim() || (!!configured && !reviewAction)
            }
          >
            {back}
          </Button>
        </form>
      )}
      {(error || ticket.failure) && (
        <p className="mt-2 text-sm text-destructive" role="alert">
          {error ?? ticket.failure?.sentence}
        </p>
      )}
    </section>
  );
}
