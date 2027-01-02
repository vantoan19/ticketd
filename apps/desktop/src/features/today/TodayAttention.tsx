import { RecordAgentFace } from "@/features/agents/RecordAgentFace";
import { use, useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { ContextMenuItem } from "@/components/ui/context-menu";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { StatusDot } from "@/components/ui/status-dot";
import { useStatusLine } from "@/components/ui/use-status-line";
import {
  automationsClient,
  type AutomationConnectorEffect,
} from "@/features/automations/client";
import { RunAgainReview } from "@/features/automations/RunAgainReview";
import {
  AutomationNavigation,
  RunNavigation,
} from "@/features/automations/navigation";
import { HarnessMark } from "@/features/chats/HarnessMark";
import {
  ChatError,
  useChatClient,
  type ChatSummary,
} from "@/features/chats/client";
import { useChatRequests } from "@/features/chats/use-chats";
import { ConflictReview } from "@/features/sync-review/ConflictReview";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { client } from "@/lib/api/client";
import { inboxClient } from "@/lib/api/inbox";
import { todayClient } from "@/lib/api/today";
import { formatTime } from "@/lib/format";
import { syncReview, type ConflictSummary } from "@/lib/sync-review-api";
import { read, useRead, useWrote } from "@/lib/workspace-reads";
import { TodayQuestions } from "./TodayQuestions";
import { TodayTicketCopy } from "./TodayTicketCopy";
import { TodayChatAttention } from "./TodayChatAttention";
import { TodayReviewAttention } from "./TodayReviewAttention";
import {
  asking,
  attentionTickets,
  attentionTitle,
  needsReading,
  tomorrowOf,
  unreadReviewEntries,
  type TodayAttentionRow,
} from "./today-attention-model";
import { useTodaySend } from "./use-today-send";
import type { useTodayAttention } from "./use-today-attention";

const runAgainReviewPending = Symbol("runAgainReviewPending");

type RunAgainReviewState = {
  row: Extract<TodayAttentionRow, { kind: "run" }>;
  name: string;
  requestId: string;
  effects: AutomationConnectorEffect[];
  failure: FailureDescription | null;
};

export type TodayOperation = {
  message?: string;
  delayed?: boolean;
  failureAction?: string;
  onFailure?: (failure: FailureDescription) => void;
  send: () => Promise<unknown>;
  outcome?: () => string;
  undo?: () => Promise<void>;
};

export function TodayAttention({
  model,
  day,
  todos,
  disabledReason,
  onOpenTicket,
  onOpenRecord,
  onGiveChatToAnotherAgent,
}: {
  model: ReturnType<typeof useTodayAttention>;
  day: string;
  todos: import("@/lib/api/today").TodayRow[];
  disabledReason?: string | null | undefined;
  onOpenTicket?: ((reference: string) => void) | undefined;
  onOpenRecord?: (target: import("@/lib/api/today").TodayRecordTarget) => void;
  onGiveChatToAnotherAgent?: ((chat: ChatSummary) => void) | undefined;
}) {
  const { attention, rows, defer, sync, conflicts, questions } = model;
  const { requestChat } = useChatRequests();
  const chats = useChatClient();
  const wrote = useWrote();
  const line = useStatusLine();
  const send = useTodaySend();
  const [reviewing, setReviewing] = useState<ConflictSummary | null>(null);
  const [conflictsOpen, setConflictsOpen] = useState(false);
  const [runReview, setRunReview] = useState<RunAgainReviewState | null>(null);
  const runAgainReturnFocus = useRef<HTMLButtonElement | null>(null);
  const [hidden, setHidden] = useState<Set<string> | null>(null);
  const [open, setOpen] = useState<{
    key: string;
    ids: ReadonlySet<number> | undefined;
    successors: readonly string[];
    shortcutsAfter: number;
    requestChange?: number;
  }>();
  const [resolvedHere, setResolvedHere] = useState<{
    key: string;
    delayUntil: number;
  }>();
  const [working, setWorking] = useState(false);
  const [problem, setProblem] = useState<{ key: string; sentence: string }>();
  const [reviewFailures, setReviewFailures] = useState(
    new Map<number, string>(),
  );
  const [departure, setDeparture] = useState("");
  const section = useRef<HTMLDivElement>(null);
  const locked = useRef(false);
  const mark = useRef<string | undefined>(undefined);

  if (hidden === null && attention && !attention.loading) {
    setHidden(
      new Set(rows.length > 6 ? rows.slice(5).map(({ key }) => key) : []),
    );
  }
  const visible = rows.filter(
    ({ key }) => !hidden?.has(key) || open?.key === key,
  );
  const selected = rows.find(({ key }) => key === open?.key);
  const members =
    selected?.kind === "review"
      ? selected.entries.filter(({ id }) => open?.ids?.has(id))
      : undefined;
  if (open && (!selected || members?.length === 0)) {
    const next =
      resolvedHere?.key === open.key
        ? rows.find(({ key }) => open.successors.includes(key))
        : undefined;
    setOpen(next && opening(next, rows, resolvedHere?.delayUntil ?? 0));
    setResolvedHere(undefined);
    if (!next && resolvedHere?.key !== open.key)
      setDeparture("It was dealt with somewhere else.");
  }

  useEffect(() => {
    if (!open || !selected || disabledReason || mark.current === open.key)
      return;
    mark.current = open.key;
    const entries = unreadReviewEntries(selected).filter(
      ({ id }) => selected.kind !== "review" || open.ids?.has(id),
    );
    const write =
      selected.kind === "chat"
        ? selected.chat.status.unseen
          ? chats.markRead(selected.chat.id)
          : undefined
        : entries.length
          ? inboxClient.setRead(
              entries.map(({ id }) => id),
              true,
            )
          : undefined;
    if (write)
      void write.then(
        () => attention?.reload(),
        (reason) => {
          const failure = describeFailure(reason, "mark the request read");
          setProblem({
            key: open.key,
            sentence: `${failure.title}. ${failure.sentence}`,
          });
        },
      );
    if (open.shortcutsAfter && document.activeElement === document.body)
      section.current
        ?.querySelector<HTMLButtonElement>("[data-today-open='true']")
        ?.focus();
  }, [open, selected, disabledReason, chats, attention]);

  function perform(row: TodayAttentionRow, operation: TodayOperation) {
    if (locked.current) return;
    setProblem(undefined);
    function failed(reason: unknown) {
      setResolvedHere(undefined);
      const description = describeFailure(
        reason,
        operation.failureAction ?? "save the action",
        {
          readable:
            operation.failureAction === "retry the message" &&
            reason instanceof ChatError &&
            reason.code === "gone",
        },
      );
      if (operation.onFailure) {
        operation.onFailure(description);
        return;
      }
      if (!section.current)
        line.show({
          tone: "error",
          message: `${description.title}. ${description.sentence}`,
          details: description.details,
        });
      setProblem({
        key: row.key,
        sentence: `${description.title}. ${description.sentence}`,
      });
    }
    async function run() {
      locked.current = true;
      setWorking(true);
      setResolvedHere({ key: row.key, delayUntil: Date.now() + 1_000 });
      try {
        if ((await operation.send()) === runAgainReviewPending) {
          setResolvedHere(undefined);
          return;
        }
        setResolvedHere({ key: row.key, delayUntil: Date.now() + 1_000 });
        attention?.reload();
        if (!operation.delayed || operation.outcome || operation.undo) {
          const message = operation.outcome?.() ?? operation.message;
          if (message)
            line.show({
              message,
              keyboardUndo: true,
              ...(operation.undo && {
                undo: async () => {
                  await operation.undo?.();
                  attention?.reload();
                },
              }),
            });
        }
      } finally {
        locked.current = false;
        setWorking(false);
      }
    }
    if (operation.delayed && operation.message)
      send.schedule({ message: operation.message, send: run, onError: failed });
    else void run().catch(failed);
  }

  function runAgain(
    row: Extract<TodayAttentionRow, { kind: "run" }>,
    name: string,
    review?: RunAgainReviewState,
  ) {
    const requestId = review?.requestId ?? crypto.randomUUID();
    perform(row, {
      message: "Run queued",
      delayed: !review,
      failureAction: "run this Automation again",
      ...(review && {
        onFailure: (failure: FailureDescription) =>
          setRunReview({ ...review, failure }),
      }),
      send: async () => {
        const result = await automationsClient.runAgain(
          row.entry.from_value,
          requestId,
          review?.effects,
          true,
        );
        if ("connector_effects" in result) {
          setRunReview({
            row,
            name,
            requestId: crypto.randomUUID(),
            effects: result.connector_effects,
            failure: null,
          });
          return runAgainReviewPending;
        }
        setRunReview(null);
      },
    });
  }

  const disabled = Boolean(disabledReason) || send.pending || working;
  const count = rows.length + questions.length + Number(conflicts.length > 0);
  const [seen, setSeen] = useState<readonly string[] | null>(null);
  const [arrival, setArrival] = useState<{ key: string; count: number }>();
  const keys = [
    ...rows.map(({ key }) => key),
    ...questions.map(({ discussion_id }) => discussion_id),
    ...(conflicts.length ? ["conflicts"] : []),
  ];
  if (seen?.join() !== keys.join()) {
    const added = keys.filter((key) => !seen?.includes(key));
    if (seen && added.length && !attention?.loading)
      setArrival({ key: added.join(), count: added.length });
    setSeen(keys);
  }
  if (!count && !departure) return null;

  return (
    <div className="today-attention mb-8" ref={section}>
      <ul aria-label="What needs you">
        {visible.map((row) => {
          if (row.kind === "needs-info")
            return (
              <li key={row.key} className="flex items-center gap-3 py-2">
                <StatusDot tone="attention" size={6} />
                <div className="min-w-0 flex-1">
                  <p className="truncate text-sm font-medium">
                    {row.question.title}
                  </p>
                  <p className="truncate text-xs text-muted-foreground">
                    {row.question.asked_by && row.question.question
                      ? `${row.question.asked_by}: ${row.question.question}`
                      : (row.question.question ?? "Waits for your answer")}
                  </p>
                </div>
                <Button
                  variant="outline"
                  size="compact"
                  aria-label={`Answer ${row.question.reference}`}
                  disabled={!onOpenTicket}
                  onClick={() => onOpenTicket?.(row.question.reference)}
                >
                  Answer
                </Button>
              </li>
            );
          const expanded = open?.key === row.key;
          if (expanded && row.kind === "review" && !members?.length)
            return null;
          const held =
            expanded && row.kind === "review" && members
              ? { ...row, entries: members }
              : row;
          const chat = held.kind === "chat" ? held.chat : undefined;
          const answered = chat?.today_answer;
          const todo = todos.find(
            ({ todo }) => todo.id === chat?.today_todo_id,
          );
          // A waiting handoff asks nothing: the row keeps the Chat's own name.
          const title =
            chat?.status.rank === "question" &&
            chat.status.detail &&
            !chat.handoff_waits
              ? chat.status.detail
              : (answered && chat?.preview) || attentionTitle(held);
          const review = held.kind === "review" ? held.entries[0] : undefined;
          const plan =
            held.kind === "review" && held.entries.length > 1
              ? review?.review_cycle?.plan_id
              : undefined;
          const fallback =
            review &&
            attention?.chats.find(
              (candidate) =>
                candidate.harness_name === review.editing_agent &&
                candidate.tickets.some(
                  ({ reference }) => reference === review.reference,
                ),
            )?.preview;
          // A status of your own that is no review: nothing to accept, only to open.
          const yourStep = review && review.to_value !== "In review";
          const detail =
            held.kind === "chat"
              ? answered
                ? (chat?.started_agent_name ??
                    todo?.todo.delegation?.agent_label ??
                    held.chat.harness_name) +
                  (answered.background_failed
                    ? " answered, then a background task failed"
                    : " answered")
                : `${held.chat.status.word} · ${held.chat.harness_name}`
              : held.kind === "run"
                ? held.entry.to_value || "This run didn’t finish."
                : (held.problem?.status.word ??
                  (held.entries.length > 1
                    ? `${held.entries.length} tickets waiting for your review`
                    : yourStep
                      ? `${review.editing_agent ?? "Command line"} moved it to ${review.to_project_status?.name ?? review.to_value}, waiting for you`
                      : `${review?.editing_agent ?? "Command line"} is waiting for your review`));
          const references = [...attentionTickets(held)];
          const reference = references.length === 1 ? references[0] : undefined;
          const reminder = references
            .map((reference) => attention?.reminders.get(reference))
            .find(Boolean);
          const openChat = () => {
            if (chat)
              requestChat({
                kind: "open",
                chatId: chat.id,
                retention: chat.retention,
              });
          };
          const giveToAnother = () => {
            if (!chat) return;
            if (onGiveChatToAnotherAgent) {
              onGiveChatToAnotherAgent(chat);
              return;
            }
            perform(held, {
              send: async () => {
                const reference =
                  chat.tickets[0]?.reference ?? chat.first_ticket;
                if (!reference) {
                  requestChat({ kind: "new" });
                  return;
                }
                const ticket = await client.showTicket(reference);
                const folder = ticket.project_id
                  ? await chats.projectFolder(ticket.project_id)
                  : null;
                requestChat({
                  kind: "new",
                  start: {
                    folder,
                    ticket: {
                      kind: "ticket",
                      id: ticket.id,
                      reference,
                      title: ticket.title,
                      status: ticket.status,
                    },
                  },
                });
              },
            });
          };
          function toggle() {
            mark.current = undefined;
            setDeparture("");
            setResolvedHere(undefined);
            setOpen(expanded ? undefined : opening(held, rows, 0));
          }
          const takeBack =
            chat &&
            (todo || chat.first_ticket || chat.tickets.length) &&
            !answered;
          const label =
            held.kind === "review"
              ? yourStep
                ? "Open"
                : "Review"
              : chat?.status.rank === "approval"
                ? "Decide"
                : chat?.status.rank === "question" && !chat.handoff_waits
                  ? "Answer"
                  : answered
                    ? "Read"
                    : chat?.status.can_continue
                      ? "Continue"
                      : "Open";
          const openPrimary =
            chat?.status.can_continue &&
            chat.status.attention_turn &&
            chats.continueInterrupted
              ? () =>
                  perform(held, {
                    message: `${chat.title} goes on`,
                    send: () =>
                      chats.continueInterrupted!(
                        chat.id,
                        chat.status.attention_turn!,
                      ),
                  })
              : toggle;
          const reviewIds =
            held.kind === "review"
              ? held.entries.flatMap(({ review_cycle }) =>
                  review_cycle ? [review_cycle.id] : [],
                )
              : [];
          function notToday() {
            const tomorrow = tomorrowOf(day);
            let undo: (() => Promise<void>) | undefined;
            perform(held, {
              message:
                "Not today. It’s back tomorrow, and in the Inbox until then",
              send: async () => {
                if (reviewIds.length)
                  await todayClient.deferReviews(reviewIds, tomorrow);
                else undo = defer(held);
              },
              undo: async () => {
                if (reviewIds.length)
                  await todayClient.deferReviews(reviewIds, tomorrow, true);
                else await undo?.();
              },
            });
          }
          function dismiss() {
            const turn = chat?.status.attention_turn ?? answered?.turn;
            perform(held, {
              message:
                reviewIds.length &&
                held.kind === "review" &&
                held.entries.some(({ to_value }) => to_value !== "In review")
                  ? "Dismissed. The ticket stays where it is"
                  : reviewIds.length === 1
                    ? "Dismissed. The ticket stays In review"
                    : reviewIds.length
                      ? `Dismissed ${reviewIds.length} reviews. The tickets stay In review`
                      : "Dismissed",
              send: () =>
                held.kind === "run"
                  ? automationsClient.dismissRun(held.entry.from_value, false)
                  : held.kind === "chat" && chat && turn
                    ? chats.dismissTurnAttention!(chat.id, turn, false)
                    : inboxClient.dismissReviews(reviewIds, true),
              ...(reviewIds.length && {
                undo: () => inboxClient.dismissReviews(reviewIds, false),
              }),
              ...(held.kind === "run" && {
                undo: () =>
                  automationsClient.dismissRun(held.entry.from_value, true),
              }),
              ...(chat &&
                turn && {
                  undo: () => chats.dismissTurnAttention!(chat.id, turn, true),
                }),
            });
          }
          const titleId =
            held.kind === "run"
              ? `today-run-attention-${held.entry.id}`
              : undefined;
          function reviewRunAgain(name: string, trigger?: HTMLButtonElement) {
            if (held.kind !== "run") return;
            const fallback = titleId ? document.getElementById(titleId) : null;
            runAgainReturnFocus.current =
              trigger ??
              (fallback instanceof HTMLButtonElement ? fallback : null);
            runAgain(held, name);
          }
          return (
            <ContextMenuTarget
              key={row.key}
              label={`${title} actions`}
              menu={() => (
                <>
                  <ContextMenuItem onSelect={toggle}>
                    {expanded ? "Close" : label === "Continue" ? "Open" : label}
                  </ContextMenuItem>
                  {plan && onOpenRecord && (
                    <ContextMenuItem
                      onSelect={() =>
                        onOpenRecord({ type: "record", kind: "plan", id: plan })
                      }
                    >
                      Open Plan
                    </ContextMenuItem>
                  )}
                  {reference && onOpenTicket && (
                    <ContextMenuItem onSelect={() => onOpenTicket(reference)}>
                      Open ticket
                    </ContextMenuItem>
                  )}
                  {chat && (
                    <ContextMenuItem onSelect={openChat}>
                      Open Chat
                    </ContextMenuItem>
                  )}
                  {held.kind === "review" && (
                    <TodayReviewAttention
                      entries={held.entries}
                      history={attention?.reviewHistoryNumbers}
                      disabled={disabled}
                      failures={reviewFailures}
                      setFailures={setReviewFailures}
                      menuAsk={() =>
                        setOpen({
                          ...opening(held, rows, 0),
                          requestChange: (open?.requestChange ?? 0) + 1,
                        })
                      }
                      perform={(operation) => perform(held, operation)}
                    />
                  )}
                  {held.kind === "run" && (
                    <TodayRunAttention
                      menu
                      id={held.entry.from_value}
                      disabled={disabled}
                      dismiss={dismiss}
                      onRunAgain={reviewRunAgain}
                    />
                  )}
                  {chat &&
                    (chat.status.rank === "failed" ||
                      chat.problem === "usage_limit") && (
                      <TodayChatAttention
                        menu
                        chat={chat}
                        disabled={disabled}
                        shortcutsAfter={0}
                        openChat={openChat}
                        giveToAnother={giveToAnother}
                        perform={(operation) => perform(held, operation)}
                      />
                    )}
                  {label === "Continue" && (
                    <ContextMenuItem disabled={disabled} onSelect={openPrimary}>
                      Continue
                    </ContextMenuItem>
                  )}
                  <ContextMenuItem disabled={disabled} onSelect={notToday}>
                    Not today
                  </ContextMenuItem>
                  {reference && <TodayTicketCopy reference={reference} />}
                  {takeBack ? (
                    <ContextMenuItem
                      disabled={disabled}
                      onSelect={() =>
                        perform(held, {
                          message: "Back on your to-dos",
                          send: async () => {
                            await chats.stop(chat.id);
                            await wrote();
                          },
                        })
                      }
                    >
                      Take it back
                    </ContextMenuItem>
                  ) : (
                    (held.kind !== "chat" ||
                      ((chat?.status.attention_turn ?? answered?.turn) &&
                        chats.dismissTurnAttention &&
                        chat &&
                        !asking(chat))) && (
                      <ContextMenuItem disabled={disabled} onSelect={dismiss}>
                        Dismiss
                      </ContextMenuItem>
                    )
                  )}
                </>
              )}
            >
              <li
                className="today-row-divider"
                data-arrive="row"
                onKeyDown={(event) => {
                  if (event.key === "Escape" && expanded) {
                    event.preventDefault();
                    event.stopPropagation();
                    toggle();
                    event.currentTarget
                      .querySelector<HTMLButtonElement>(
                        "[data-today-attention-title]",
                      )
                      ?.focus();
                  } else if (
                    !event.defaultPrevented &&
                    /^[1-9]$/.test(event.key) &&
                    event.target instanceof HTMLButtonElement &&
                    event.target.hasAttribute("data-today-attention-title") &&
                    expanded &&
                    Date.now() >= (open?.shortcutsAfter ?? 0) &&
                    !event.repeat &&
                    !event.altKey &&
                    !event.ctrlKey &&
                    !event.metaKey &&
                    !event.shiftKey
                  ) {
                    event.currentTarget
                      .querySelector<HTMLButtonElement>(
                        `[data-today-choice="${event.key}"]`,
                      )
                      ?.click();
                  }
                }}
              >
                <div className="today-row-main min-h-14">
                  {review?.agent_id ? (
                    <RecordAgentFace id={review.agent_id} />
                  ) : chat ? (
                    <HarnessMark
                      harness={chat.harness_id ?? ""}
                      name={chat.harness_name}
                      decorative
                    />
                  ) : (
                    <span className="justify-self-center">
                      <DesktopIcon
                        name={held.kind === "run" ? "Zap" : "ClipboardCheck"}
                        size={16}
                      />
                    </span>
                  )}
                  <button
                    type="button"
                    className="min-w-0 rounded-sm py-2 text-left text-sm focus-visible:ring-2 focus-visible:ring-ring"
                    id={titleId}
                    data-today-attention-title
                    data-today-open={expanded}
                    aria-expanded={expanded}
                    onClick={toggle}
                    onKeyDown={(event) => {
                      if (event.key !== "ArrowUp" && event.key !== "ArrowDown")
                        return;
                      const titles = [
                        ...(section.current?.querySelectorAll<HTMLButtonElement>(
                          "[data-today-attention-title]",
                        ) ?? []),
                      ];
                      const index = titles.indexOf(event.currentTarget);
                      const next =
                        titles[index + (event.key === "ArrowDown" ? 1 : -1)];
                      if (next) {
                        event.preventDefault();
                        next.focus();
                      }
                    }}
                  >
                    <span className="flex items-baseline gap-1.5 font-medium wrap-anywhere">
                      {needsReading(held) && (
                        <StatusDot tone="attention" size={5} />
                      )}
                      <span>{title}</span>
                    </span>
                    <span className="mt-0.5 block text-ui leading-(--text-ui-line) wrap-anywhere text-muted-foreground">
                      {detail}
                      {reminder &&
                        ` · Reminder at ${formatTime(new Date(reminder))}`}
                    </span>
                  </button>
                  <Button
                    type="button"
                    variant={expanded ? "ghost" : "outline"}
                    size="compact"
                    className={expanded ? undefined : "min-w-18"}
                    aria-label={`${expanded ? "Close" : label} ${title}`}
                    disabled={!expanded && label === "Continue" && disabled}
                    onClick={expanded ? toggle : openPrimary}
                  >
                    {expanded ? (
                      <DesktopIcon name="ChevronUp" size={14} />
                    ) : (
                      label
                    )}
                  </Button>
                </div>
                {expanded && (
                  <div className="today-row-details pb-4">
                    {held.kind === "review" ? (
                      <TodayReviewAttention
                        entries={held.entries}
                        requestChange={open?.requestChange}
                        history={attention?.reviewHistoryNumbers}
                        fallback={fallback}
                        disabled={disabled}
                        failures={reviewFailures}
                        setFailures={setReviewFailures}
                        openTicket={onOpenTicket}
                        perform={(operation) => perform(held, operation)}
                      />
                    ) : held.kind === "chat" ? (
                      <TodayChatAttention
                        chat={held.chat}
                        complete={
                          answered && todo
                            ? () =>
                                perform(held, {
                                  message: "Done",
                                  send: async () => {
                                    await todayClient.write(
                                      {
                                        operation: "done",
                                        undo: false,
                                        row: todo.todo.id,
                                        day: { date: day },
                                      },
                                      crypto.randomUUID(),
                                    );
                                    await wrote();
                                  },
                                })
                            : undefined
                        }
                        disabled={disabled}
                        shortcutsAfter={open?.shortcutsAfter ?? 0}
                        openChat={openChat}
                        giveToAnother={giveToAnother}
                        perform={(operation) => perform(held, operation)}
                      />
                    ) : (
                      <TodayRunAttention
                        id={held.entry.from_value}
                        disabled={disabled}
                        dismiss={dismiss}
                        onRunAgain={reviewRunAgain}
                      />
                    )}
                  </div>
                )}
                {!expanded &&
                  problem?.key !== held.key &&
                  held.kind === "review" &&
                  held.entries.map(({ id }) => {
                    const failure = reviewFailures.get(id);
                    return (
                      failure && (
                        <p
                          key={id}
                          role="alert"
                          className="today-row-details pb-2 text-sm text-destructive"
                        >
                          {failure}
                        </p>
                      )
                    );
                  })}
                {problem?.key === held.key && (
                  <p
                    role="alert"
                    className="today-row-details pb-2 text-sm text-destructive"
                  >
                    {problem.sentence}
                  </p>
                )}
              </li>
            </ContextMenuTarget>
          );
        })}
        <TodayQuestions questions={questions} chats={attention?.chats ?? []} />
        {conflicts.length > 0 && (
          <li className="today-row-divider">
            <div className="today-row-main min-h-14">
              <DesktopIcon name="RefreshCw" size={16} />
              <div className="text-sm">
                Changed on two computers
                <p className="text-xs text-muted-foreground">
                  {conflicts.length} to review
                </p>
              </div>
              <Button
                size="sm"
                variant="outline"
                aria-expanded={conflictsOpen}
                onClick={() => {
                  setConflictsOpen((current) => !current);
                  const unread = conflicts
                    .filter(({ read }) => !read)
                    .map(({ id }) => id);
                  if (!conflictsOpen && unread.length && !disabledReason)
                    void syncReview
                      .setRead(unread, true)
                      .then(sync.reload, () => {});
                }}
              >
                Review
              </Button>
            </div>
            {conflictsOpen && (
              <ul className="today-row-details pb-2">
                {conflicts.map(({ id, conflict, title, summary }) => (
                  <li key={id}>
                    <Button
                      size="sm"
                      variant="ghost"
                      onClick={() => setReviewing(conflict!)}
                    >
                      {title}
                    </Button>
                    <span className="text-xs text-muted-foreground">
                      {summary}
                    </span>
                  </li>
                ))}
              </ul>
            )}
          </li>
        )}
      </ul>
      <RunAgainReview
        automationName={runReview?.name}
        effects={runReview?.effects ?? null}
        busy={working}
        onClose={() => setRunReview(null)}
        onRunAgain={() =>
          runReview && runAgain(runReview.row, runReview.name, runReview)
        }
        returnFocus={runAgainReturnFocus}
        failure={runReview?.failure ?? null}
      />
      {reviewing && (
        <ConflictReview
          conflict={reviewing}
          onClose={() => setReviewing(null)}
          onResolved={async () => {
            await wrote();
            sync.reload();
          }}
        />
      )}
      {rows.length > visible.length && (
        <Button variant="ghost" size="sm" onClick={() => setHidden(new Set())}>
          Show {rows.length - visible.length} more
        </Button>
      )}
      <div
        role="status"
        className={departure ? "text-xs text-muted-foreground" : "sr-only"}
      >
        {departure ||
          (arrival && (
            <span key={arrival.key}>
              {arrival.count === 1
                ? "One new thing needs you."
                : `${arrival.count} new things need you.`}
            </span>
          ))}
      </div>
    </div>
  );
}

function opening(
  row: TodayAttentionRow,
  rows: readonly TodayAttentionRow[],
  shortcutsAfter: number,
) {
  return {
    key: row.key,
    ids:
      row.kind === "review"
        ? new Set(row.entries.map(({ id }) => id))
        : undefined,
    successors: rows
      .slice(rows.findIndex(({ key }) => key === row.key) + 1)
      .map(({ key }) => key),
    shortcutsAfter,
  };
}

const runRead = read({
  key: "today-attention-run",
  call: async (id: string) => {
    const [run, automations] = await Promise.all([
      automationsClient.run(id),
      automationsClient.automations(),
    ]);
    return automations.find(({ id }) => id === run.automation_id) ?? null;
  },
  failure: "read the run",
});

function TodayRunAttention({
  menu,
  id,
  disabled,
  dismiss,
  onRunAgain,
}: {
  menu?: boolean;
  id: string;
  disabled: boolean;
  dismiss: () => void;
  onRunAgain: (name: string, trigger?: HTMLButtonElement) => void;
}) {
  const openRun = use(RunNavigation);
  const openAutomation = use(AutomationNavigation);
  const run = useRead(runRead, id);
  const automation = run.value;
  const canRunAgain = automation?.problems.length === 0;
  const openIncompleteAutomation =
    automation?.problems.length && openAutomation
      ? () => openAutomation(automation.id)
      : undefined;
  if (menu)
    return (
      <>
        {openRun && (
          <ContextMenuItem onSelect={() => openRun(id)}>
            Open run
          </ContextMenuItem>
        )}
        {openIncompleteAutomation ? (
          <ContextMenuItem onSelect={openIncompleteAutomation}>
            Open Automation
          </ContextMenuItem>
        ) : canRunAgain ? (
          <ContextMenuItem
            disabled={disabled}
            onSelect={() => onRunAgain(automation.name)}
          >
            Run again
          </ContextMenuItem>
        ) : null}
      </>
    );
  return (
    <>
      {run.failure && (
        <p role="alert" className="text-sm text-destructive">
          {run.failure.sentence}
        </p>
      )}
      <div className="flex flex-wrap gap-2">
        {openRun && (
          <Button size="sm" variant="outline" onClick={() => openRun(id)}>
            Open run
          </Button>
        )}
        {openIncompleteAutomation ? (
          <Button
            size="sm"
            variant="outline"
            onClick={openIncompleteAutomation}
          >
            Open Automation
          </Button>
        ) : canRunAgain ? (
          <Button
            size="sm"
            disabled={disabled}
            onClick={(event) =>
              onRunAgain(automation.name, event.currentTarget)
            }
          >
            Run again
          </Button>
        ) : null}
        <Button size="sm" variant="ghost" disabled={disabled} onClick={dismiss}>
          Dismiss
        </Button>
      </div>
    </>
  );
}
