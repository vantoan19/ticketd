import {
  type ReactNode,
  useContext,
  useEffect,
  useId,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import { client } from "@/lib/api/client";
import { historyClient } from "@/lib/api/history";
import { documents } from "@/features/documents/api";
import { whiteboardApi } from "@/features/whiteboards/api";
import { useChatClient, type ChatSummary } from "@/features/chats/client";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { PaneHeader } from "@/components/ui/list-header";
import { StatusLineRegion } from "@/components/ui/status-line";
import {
  StatusLineContext,
  useStatusLine,
  type StatusLineAction,
} from "@/components/ui/use-status-line";
import {
  SegmentedTab,
  SegmentedTabList,
} from "@/components/ui/segmented-control";
import { PastDays, UpcomingDays } from "./TodayDays";
import { formatDate, moveReminder, nextDate } from "./today-date";
import { AutomationNavigation } from "@/features/automations/navigation";
import { useRollover } from "./use-rollover";
import { WaitingGate } from "@/components/ui/waiting";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  todayClient,
  type TodayAction,
  type TodayBucket,
  type TodayList,
  type TodayRow,
  type TodayReminderChange,
  type TodayRecordTarget,
  type TodayTarget,
} from "@/lib/api/today";
import { useWaitingDelay } from "@/lib/waiting";
import { useRead, useWrote } from "@/lib/workspace-reads";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { TodayGiveMenu } from "./TodayGivePicker";
import { useTodayRecipients, type GiveChoice } from "./use-today-recipients";
import { useTodayGive } from "./use-today-give";
import { TodayComposer } from "./TodayComposer";
import { TodayPictures } from "./TodayPictures";
import { TodayPlanning } from "./TodayPlanning";
import { TodayTodo } from "./TodayTodo";
import { TodayWorking } from "./TodayWorking";
import { TodayAttention } from "./TodayAttention";
import { TodayFinishedNotices } from "./TodayFinishedNotices";
import { useTodayAttention } from "./use-today-attention";
import { TodayPlaces, todayRead, type TodayPlace } from "./today-context";
import "./today.css";

type TodayProps = {
  disabledReason?: string | null;
  focusWork?: { reference: string } | undefined;
  projects?: readonly TodayPlace[];
  plans?: readonly TodayPlace[];
  onNewAgent?: () => void;
  migrationHint?: (day: string) => ReactNode;
  onOpenTicket?: (reference: string) => void;
  onGiveChatToAnotherAgent?: (chat: ChatSummary) => void;
  onOpenRecord?: (target: TodayRecordTarget) => void;
};

export function Today(props: TodayProps) {
  const shellLine = useContext(StatusLineContext);
  const openAutomation = useContext(AutomationNavigation);
  const recipients = useTodayRecipients(!props.disabledReason);
  const result = useRead(todayRead, null);
  const [tab, setTab] = useState<(typeof tabs)[number]>("Today");
  const tabId = useId();
  const { list, onFocusCapture, onBlurCapture } = useRollover(
    result.value,
    result.retry,
  );
  const waiting = useWaitingDelay(result.status === "loading");
  const content = (
    <div
      className="flex min-h-0 flex-1 flex-col"
      role="tabpanel"
      id={`${tabId}-panel`}
      aria-labelledby={`${tabId}-${tab}`}
      onFocusCapture={onFocusCapture}
      onBlurCapture={onBlurCapture}
    >
      {result.failure && (
        <div
          role="alert"
          className="today-list mx-auto flex w-full flex-wrap items-center gap-2 px-4 pt-4 text-sm sm:px-8"
        >
          <p>
            {result.failure.title}. {result.failure.sentence}
          </p>
          <Button
            variant="outline"
            size="sm"
            onClick={() => void result.retry()}
          >
            Retry
          </Button>
        </div>
      )}
      {list ? (
        <TodayPlaces.Provider
          value={{ projects: props.projects, plans: props.plans }}
        >
          <TodayPlanning
            day={list.day}
            recipients={recipients ?? []}
            place={
              tab === "Today" ? "today" : tab === "Past" ? "past" : "upcoming"
            }
            onNewAgent={props.onNewAgent}
            onOpenTicket={props.onOpenTicket}
            onOpenChat={
              props.onOpenRecord
                ? (id) =>
                    props.onOpenRecord?.({ type: "record", kind: "chat", id })
                : undefined
            }
            render={(suggestions, conversation, giveChoices) => (
              <>
                <div className="today-scroll min-h-0 flex-1 overflow-auto">
                  <div className="today-list mx-auto px-4 py-6 sm:px-8 sm:py-10">
                    <TodayFinishedNotices
                      day={list.day}
                      visible={tab === "Today"}
                      onLook={() => setTab("Today")}
                    />
                    {tab === "Today" && (
                      <CurrentDay
                        {...props}
                        list={list}
                        recipients={giveChoices}
                        suggestions={suggestions}
                        onSeeTomorrow={() => setTab("Upcoming")}
                      />
                    )}
                    {tab === "Past" && <PastDays day={list.day} {...props} />}
                    {tab === "Upcoming" && (
                      <UpcomingDays
                        day={list.day}
                        onOpenAutomation={openAutomation ?? undefined}
                      >
                        {(group) => (
                          <TodayListContent
                            {...props}
                            key={
                              typeof group.bucket === "object"
                                ? group.bucket.date
                                : "later"
                            }
                            list={{ ...list, rows: group.rows }}
                            bucket={group.bucket}
                            recipients={giveChoices}
                          />
                        )}
                      </UpcomingDays>
                    )}
                  </div>
                </div>
                {conversation && (
                  <div className="today-list mx-auto w-full px-4 pt-2 pb-3 sm:px-8 sm:pb-4">
                    {conversation}
                  </div>
                )}
              </>
            )}
          />
        </TodayPlaces.Provider>
      ) : (
        <WaitingGate when={waiting} label="Reading Today">
          <p className="today-list mx-auto w-full p-8 text-sm text-muted-foreground">
            Reading Today…
          </p>
        </WaitingGate>
      )}
    </div>
  );
  return (
    <section className="today flex min-h-0 min-w-0 flex-1 flex-col bg-(--surface)">
      <PaneHeader
        title="Today"
        icon={<DesktopIcon name="Calendar" />}
        actions={
          <SegmentedTabList aria-label="Days">
            {tabs.map((name, index) => (
              <SegmentedTab
                key={name}
                id={`${tabId}-${name}`}
                aria-controls={`${tabId}-panel`}
                aria-selected={tab === name}
                tabIndex={tab === name ? 0 : -1}
                onClick={() => setTab(name)}
                onKeyDown={(event) => {
                  const next = {
                    ArrowLeft: (index + tabs.length - 1) % tabs.length,
                    ArrowRight: (index + 1) % tabs.length,
                    Home: 0,
                    End: tabs.length - 1,
                  }[event.key];
                  if (next === undefined) return;
                  const name = tabs[next];
                  if (!name) return;
                  event.preventDefault();
                  setTab(name);
                  document.getElementById(`${tabId}-${name}`)?.focus();
                }}
              >
                {name}
              </SegmentedTab>
            ))}
          </SegmentedTabList>
        }
      />
      {shellLine ? content : <StatusLineRegion>{content}</StatusLineRegion>}
    </section>
  );
}

const tabs = ["Past", "Today", "Upcoming"] as const;

function CurrentDay(
  props: TodayProps & {
    list: TodayList;
    recipients: GiveChoice[] | undefined;
    suggestions: ReactNode;
    onSeeTomorrow: () => void;
  },
) {
  const attention = useTodayAttention(props.list);
  const status = useStatusLine();
  const previous = useRef(props.list.day);
  useEffect(() => {
    const day = props.list.day;
    if (day <= previous.current) return;
    previous.current = day;
    status.show({
      message: `It’s ${formatDate(day, { weekday: "long" })}. What you didn’t finish is still here`,
    });
  }, [props.list.day, status]);
  return (
    <TodayListContent
      {...props}
      needsCount={
        attention.rows.length +
        attention.questions.length +
        Number(attention.conflicts.length > 0)
      }
      occupied={attention.occupied}
      occupiedTodos={attention.occupiedTodos}
      workingCount={attention.working.length}
      working={
        <TodayWorking
          rows={attention.working}
          focusWork={props.focusWork}
          now={attention.now}
          disabled={Boolean(props.disabledReason)}
          onOpenTicket={props.onOpenTicket}
        />
      }
      attention={(giveToAnother) => (
        <TodayAttention
          model={attention}
          day={props.list.day}
          todos={props.list.rows}
          {...props}
          onGiveChatToAnotherAgent={
            props.onGiveChatToAnotherAgent ?? giveToAnother
          }
        />
      )}
    />
  );
}

function TodayListContent({
  list,
  disabledReason,
  onOpenTicket,
  onOpenRecord,
  migrationHint,
  suggestions,
  bucket,
  recipients,
  attention,
  occupied,
  occupiedTodos,
  working,
  workingCount = 0,
  needsCount = 0,
  onSeeTomorrow,
}: TodayProps & {
  list: TodayList;
  recipients: GiveChoice[] | undefined;
  bucket?: TodayBucket;
  suggestions?: ReactNode;
  attention?: (giveToAnother: (chat: ChatSummary) => void) => ReactNode;
  occupied?: ReadonlySet<string>;
  occupiedTodos?: ReadonlySet<string>;
  working?: ReactNode;
  workingCount?: number;
  needsCount?: number;
  onSeeTomorrow?: () => void;
}) {
  const { day, rows } = list;
  const destination = bucket ?? { date: day };
  const workDay = typeof destination === "object" ? destination.date : day;
  const giving = useTodayGive();
  const [handoff, setHandoff] = useState<ChatSummary>();
  const open = rows.filter(
    (row) =>
      !row.tick?.done &&
      !occupiedTodos?.has(row.todo.id) &&
      !occupied?.has(row.source.reference ?? ""),
  );
  const counts = (row: TodayRow) =>
    !row.source.trashed &&
    row.source.status !== "Canceled" &&
    row.source.status !== "Duplicate";
  const done = rows.filter((row) => row.tick?.done && counts(row));
  // A personal untick can keep a listed to-do open after its ticket closes.
  const listedReferences = new Set(
    [...open, ...done].map(({ source }) => source.reference),
  );
  const completed =
    bucket === undefined
      ? (list.completed_tickets ?? []).filter(
          ({ reference }) => !listedReferences.has(reference),
        )
      : [];
  const doneCount = done.length + completed.length;
  const openReferences = new Set([
    ...open
      .filter(counts)
      .flatMap(({ source }) => (source.reference ? [source.reference] : [])),
    ...(occupied ?? []),
  ]);
  for (const { reference } of completed) openReferences.delete(reference);
  for (const { source } of done)
    if (source.reference) openReferences.delete(source.reference);
  const [hidden, setHidden] = useState(
    () =>
      new Set(open.length > 7 ? open.slice(5).map(({ todo }) => todo.id) : []),
  );
  const [foldDay, setFoldDay] = useState(day);
  if (foldDay !== day) {
    setFoldDay(day);
    setHidden(
      new Set(open.length > 7 ? open.slice(5).map(({ todo }) => todo.id) : []),
    );
  }
  const [doneOpen, setDoneOpen] = useState(false);
  const [expanded, setExpanded] = useState<string>();
  const [problem, setProblem] = useState<{
    row: string | undefined;
    message: string;
  }>();
  const [busy, setBusy] = useState(false);
  const form = useRef<HTMLTextAreaElement>(null);
  const rowButtons = useRef(new Map<string, HTMLButtonElement>());
  const dragSource = useRef<string>(null);
  const lastAdd = useRef<{ words: string; requestId: string }>(null);
  const writing = useRef(false);
  const wrote = useWrote();
  const status = useStatusLine();
  const chat = useChatClient();
  const visible = open.filter(
    ({ todo, reminder }) => reminder?.due || !hidden.has(todo.id),
  );
  const labelDate = new Date(`${day}T12:00:00Z`);
  const total =
    doneCount +
    openReferences.size +
    open.filter((row) => counts(row) && !row.source.reference).length;
  const dateNumber = new Intl.DateTimeFormat(undefined, {
    day: "numeric",
    timeZone: "UTC",
  }).format(labelDate);
  const [departed, setDeparted] = useState(rows);
  const [arrival, setArrival] = useState<{
    names: string[];
    sequence: number;
  }>();
  if (departed !== rows) {
    const prior = new Set(departed.map(({ todo }) => todo.id));
    const arrivals = rows.filter(
      ({ todo, tick }) => !tick?.done && !prior.has(todo.id),
    );
    setDeparted(rows);
    if (arrivals.length && !busy)
      setArrival({
        names: arrivals.map(({ source }) => source.title),
        sequence: (arrival?.sequence ?? 0) + 1,
      });
  }

  function focusRow(id?: string) {
    (id ? rowButtons.current.get(id) : form.current)?.focus({
      preventScroll: true,
    });
  }

  async function undo(requestId: string, undoId: string) {
    if (writing.current || disabledReason) return;
    writing.current = true;
    setBusy(true);
    try {
      await todayClient.write(
        { operation: "undo", request_id: requestId },
        undoId,
      );
    } finally {
      try {
        await wrote();
      } finally {
        writing.current = false;
        setBusy(false);
      }
    }
  }

  async function save(
    action: TodayAction | null,
    notice: string,
    options: {
      row?: string;
      requestId?: string;
      leaves?: boolean;
      batch?: TodayTarget[];
      secondaryAction?: StatusLineAction;
      onSaved?: (row: string) => void;
      reminder?: TodayReminderChange;
    } = {},
  ) {
    if (writing.current || disabledReason) return false;
    const requestId = options.requestId ?? crypto.randomUUID();
    const id = options.row;
    writing.current = true;
    setBusy(true);
    setProblem(undefined);
    try {
      const { reminder } = options;
      const changes = reminder
        ? [await todayClient.changeReminder(reminder, action, requestId)]
        : options.batch
          ? await todayClient.addMany(options.batch, destination, requestId)
          : action
            ? [await todayClient.write(action, requestId)]
            : [];
      const duplicate =
        !reminder &&
        action?.operation === "add" &&
        changes.length === 1 &&
        changes[0]?.previous_todo?.revision === changes[0]?.todo.revision &&
        changes[0]?.todo.id;
      if (duplicate) {
        setHidden((current) => {
          const next = new Set(current);
          next.delete(duplicate);
          return next;
        });
        if (rows.some(({ todo, tick }) => todo.id === duplicate && tick?.done))
          setDoneOpen(true);
      }
      if (options.leaves && id) {
        const index = visible.findIndex(({ todo }) => todo.id === id);
        if (
          rowButtons.current
            .get(id)
            ?.closest("li")
            ?.contains(document.activeElement)
        )
          focusRow(visible[index + 1]?.todo.id ?? visible[index - 1]?.todo.id);
        setExpanded(undefined);
      }
      await wrote();
      if (duplicate)
        requestAnimationFrame(() => {
          focusRow(duplicate);
          rowButtons.current
            .get(duplicate)
            ?.scrollIntoView?.({ block: "nearest" });
        });
      const undoId = crypto.randomUUID();
      status.show(
        duplicate
          ? { message: "It’s on your list already" }
          : {
              message: notice,
              undo: reminder
                ? async () => {
                    await todayClient.changeReminder(
                      {
                        reference: reminder.reference,
                        expected: reminder.due_at,
                        due_at: reminder.expected,
                      },
                      action
                        ? { operation: "undo", request_id: requestId }
                        : null,
                      undoId,
                    );
                    await wrote();
                  }
                : options.batch
                  ? async () => {
                      await todayClient.undoMany(requestId, undoId);
                      await wrote();
                    }
                  : () => undo(requestId, undoId),
              keyboardUndo: true,
              ...(options.secondaryAction && {
                secondaryAction: options.secondaryAction,
              }),
            },
      );
      if (changes[0]) options.onSaved?.(changes[0].todo.id);
      return true;
    } catch (reason) {
      const failure = describeFailure(reason, "save the to-do");
      setProblem({ row: id, message: `${failure.title}. ${failure.sentence}` });
      return false;
    } finally {
      writing.current = false;
      setBusy(false);
    }
  }

  async function add(
    targets: TodayTarget[],
    remaining = 0,
    give?: GiveChoice,
    bucket: TodayBucket = destination,
  ) {
    const [target] = targets;
    if (!target) return false;
    const key = JSON.stringify([targets, bucket]);
    const attempt =
      lastAdd.current?.words === key
        ? lastAdd.current
        : { words: key, requestId: crypto.randomUUID() };
    lastAdd.current = attempt;
    const saved = await save(
      { operation: "add", target, day: bucket },
      targets.length > 1
        ? `${targets.length} to-dos added${remaining ? `. ${remaining} lines left in the field` : ""}`
        : target.type === "text"
          ? `Added to your to-dos. ${target.words}`
          : "Added to your to-dos",
      {
        requestId: attempt.requestId,
        ...(give && { onSaved: (id: string) => giving.give(id, give) }),
        ...(targets.length > 1 && { batch: targets }),
      },
    );
    if (saved) lastAdd.current = null;
    return saved;
  }

  async function tick(row: TodayRow) {
    const undo = Boolean(row.tick?.done);
    const id = row.todo.id;
    const { reference, externally_owned, trashed, status: kind } = row.source;
    if (
      disabledReason ||
      writing.current ||
      destination === "later" ||
      (!row.reminder && externally_owned && kind === "Done")
    )
      return;
    const ticket =
      reference && !externally_owned && !trashed ? reference : null;
    if (undo && ticket && kind === "Done") {
      try {
        const [saved, history] = await Promise.all([
          client.showTicket(ticket),
          historyClient.list(ticket),
        ]);
        const last = history
          .filter(
            ({ kind, to_value, from_value }) =>
              kind === "status" && to_value === "Done" && from_value !== "Done",
          )
          .at(-1);
        await client.changeTicket(ticket, {
          status: last?.from_value || "Todo",
          expected_status: "Done",
          expected_status_history_number: saved.status_history_number ?? 0,
          ...(last?.from_project_status && {
            project_status: last.from_project_status.id,
          }),
        });
      } catch (reason) {
        const failure = describeFailure(reason, "reopen the ticket");
        setProblem({
          row: id,
          message: `${failure.title}. ${failure.sentence}`,
        });
        return;
      }
    }
    await save(
      row.reminder?.standalone
        ? null
        : { operation: "done", row: id, undo, day: destination },
      undo ? "Back on your to-dos" : "Done",
      {
        row: id,
        leaves: !undo,
        ...(row.reminder &&
          reference && {
            reminder: {
              reference,
              expected: row.reminder.due_at,
              due_at: null,
            },
          }),
        ...(ticket &&
          !undo &&
          kind !== "Done" &&
          !row.reminder?.standalone &&
          kind !== "Canceled" &&
          kind !== "Duplicate" && {
            secondaryAction: {
              label: "Move ticket to Done",
              run: async () => {
                await client.changeTicket(ticket, {
                  status: "Done",
                  ...(kind && { expected_status: kind }),
                });
                await wrote();
              },
            },
          }),
      },
    );
  }

  async function restoreSource(row: TodayRow) {
    const { target } = row.todo;
    if (target.type !== "record" || writing.current || disabledReason) return;
    const requestId = crypto.randomUUID();
    writing.current = true;
    setBusy(true);
    try {
      switch (target.kind) {
        case "ticket":
          if (row.source.reference)
            await client.setTrashed(row.source.reference, false);
          break;
        case "document":
          await documents.setTrashed(target.id, false, requestId);
          break;
        case "whiteboard":
          await whiteboardApi.setBoardTrashed(target.id, false);
          break;
        case "chat":
          await chat.restore(target.id);
          break;
        default:
          return;
      }
      await wrote();
      status.show({ message: "Restored from Trash" });
    } catch (reason) {
      const failure = describeFailure(reason, "restore the record");
      setProblem({
        row: row.todo.id,
        message: `${failure.title}. ${failure.sentence}`,
      });
    } finally {
      writing.current = false;
      setBusy(false);
    }
  }

  function move(source: string, target: string) {
    const from = open.findIndex(({ todo }) => todo.id === source);
    const to = open.findIndex(({ todo }) => todo.id === target);
    if (from < 0 || to < 0 || from === to) return;
    const position = from < to ? { after: target } : { before: target };
    void save(
      destination === "later"
        ? { operation: "change", row: source, ...position }
        : { operation: "reorder", row: source, day: workDay, ...position },
      "Moved to-do",
      { row: source },
    );
  }

  function rowKey(event: KeyboardEvent<HTMLButtonElement>, row: TodayRow) {
    const id = row.todo.id;
    if (
      event.key === " " &&
      !event.altKey &&
      !event.ctrlKey &&
      !event.metaKey
    ) {
      event.preventDefault();
      void tick(row);
    }
    if (event.key === "ArrowUp" || event.key === "ArrowDown") {
      if (event.ctrlKey || event.metaKey) return;
      event.preventDefault();
      const group = row.tick ? done : visible;
      const index = group.findIndex(({ todo }) => todo.id === id);
      const next = group[index + (event.key === "ArrowDown" ? 1 : -1)];
      if (!next) return;
      if (event.altKey && !row.tick) move(id, next.todo.id);
      else if (!event.altKey) focusRow(next.todo.id);
    }
  }

  function schedule(row: TodayRow, next: TodayBucket) {
    const { todo, reminder, source } = row;
    if (
      todo.bucket === "later"
        ? next === "later"
        : next !== "later" && todo.bucket.date === next.date
    )
      return;
    const { reference } = source;
    const linkedReminder =
      reminder && reference
        ? {
            reference,
            expected: reminder.due_at,
            due_at:
              next === "later"
                ? null
                : moveReminder(reminder.due_at, next.date),
          }
        : undefined;
    const action = reminder?.standalone
      ? next === "later"
        ? ({ operation: "add", target: todo.target, day: next } as const)
        : null
      : ({ operation: "change", row: todo.id, day: next } as const);
    const notice =
      next === "later"
        ? "Moved to Later"
        : next.date === day
          ? "Moved to Today"
          : next.date === nextDate(day)
            ? "Moved to tomorrow"
            : `Moved to ${formatDate(next.date, { weekday: "long", month: "short", day: "numeric" })}`;
    void save(action, notice, {
      row: todo.id,
      leaves: true,
      ...(linkedReminder && { reminder: linkedReminder }),
    });
  }

  function renderRow(row: TodayRow) {
    const {
      todo: { id },
      source,
    } = row;
    const reference = source.reference;
    const reminder = row.reminder;
    const attempt = giving.attempts[id];
    const delegatable =
      Boolean(recipients?.length) &&
      !reminder?.standalone &&
      !row.tick?.done &&
      !source.trashed &&
      !source.missing &&
      !source.archived &&
      (!source.status ||
        source.status === "Todo" ||
        source.status === "In progress") &&
      (row.todo.target.type === "text" || row.todo.target.kind === "ticket");
    return (
      <TodayTodo
        deviceId={list.device_id}
        key={id}
        row={row}
        day={day}
        planned={bucket !== undefined}
        onSchedule={(day) => schedule(row, day)}
        onDeleteReminder={
          reminder && reference
            ? () =>
                void save(null, "Reminder deleted", {
                  row: id,
                  leaves: reminder.standalone,
                  reminder: {
                    reference,
                    expected: reminder.due_at,
                    due_at: null,
                  },
                })
            : undefined
        }
        expanded={expanded === id}
        disabled={Boolean(disabledReason)}
        busy={busy}
        error={problem?.row === id ? problem.message : undefined}
        give={
          delegatable && (
            <TodayGiveMenu
              reference={reference}
              expanded={expanded === id}
              title={source.title}
              choices={recipients}
              disabled={
                Boolean(disabledReason) ||
                source.blocked === true ||
                giving.pending ||
                attempt?.state === "starting"
              }
              onChoose={(choice) => giving.give(id, choice)}
            />
          )
        }
        giveStatus={
          attempt?.state === "starting" ? (
            <div className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
              <span role="status">Starting {attempt.choice.name}…</span>
              {attempt.chat && (
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  onClick={() => void giving.stop(id)}
                >
                  Stop
                </Button>
              )}
            </div>
          ) : attempt?.state === "failed" ? (
            <div className="flex flex-wrap items-center gap-2 text-sm">
              <p role="alert" className="text-destructive">
                {attempt.error}
              </p>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                disabled={Boolean(disabledReason) || giving.pending}
                onClick={() => giving.retry(id)}
              >
                Retry
              </Button>
              {attempt.details && (
                <details>
                  <summary>Details</summary>
                  <p className="wrap-anywhere text-muted-foreground">
                    {attempt.details}
                  </p>
                </details>
              )}
            </div>
          ) : undefined
        }
        titleRef={(node) => {
          if (node) rowButtons.current.set(id, node);
          else rowButtons.current.delete(id);
        }}
        onToggle={() => setExpanded((value) => (value === id ? undefined : id))}
        onClose={() => {
          setExpanded(undefined);
          requestAnimationFrame(() => focusRow(id));
        }}
        onKeyDown={(event) => rowKey(event, row)}
        onTick={() => void tick(row)}
        onRestore={source.trashed ? () => void restoreSource(row) : undefined}
        onEdit={(fields) =>
          save({ operation: "change", row: id, ...fields }, "Updated to-do", {
            row: id,
          })
        }
        onRemove={() =>
          void save(
            { operation: "remove", row: id },
            row.todo.target.type === "text"
              ? "Deleted"
              : "Off your list. The ticket stays",
            { row: id, leaves: true },
          )
        }
        onOpenRecord={
          row.todo.target.type === "record" &&
          !source.missing &&
          !source.trashed
            ? row.todo.target.kind === "ticket"
              ? reference && onOpenTicket
                ? () => onOpenTicket(reference)
                : undefined
              : onOpenRecord
                ? () => {
                    if (row.todo.target.type === "record")
                      onOpenRecord(row.todo.target);
                  }
                : undefined
            : undefined
        }
        onDragStart={(event) => {
          dragSource.current = id;
          event.dataTransfer.effectAllowed = "move";
          event.dataTransfer.setData("text/plain", id);
        }}
        onDragEnd={() => {
          dragSource.current = null;
        }}
        onDragOver={(event) => {
          if (!dragSource.current || dragSource.current === id) return;
          event.preventDefault();
          event.dataTransfer.dropEffect = "move";
        }}
        onDrop={(event) => {
          if (!dragSource.current) return;
          event.preventDefault();
          move(dragSource.current, id);
          dragSource.current = null;
        }}
      />
    );
  }

  return (
    <>
      {bucket === undefined && (
        <header className="mb-4 flex items-center gap-3.5 sm:mb-5 sm:gap-4">
          <span
            className="today-date relative shrink-0 leading-none tabular-nums"
            aria-hidden="true"
          >
            {dateNumber}
            <span
              className="today-date-ink"
              style={{
                clipPath: `inset(${100 - (100 * doneCount) / Math.max(1, total)}% 0 0)`,
              }}
            >
              {dateNumber}
            </span>
          </span>
          <div className="min-w-0">
            <h2 className="text-(length:--text-ticket-title-compact) leading-(--text-ticket-title-compact-line) font-medium tracking-tight text-balance sm:text-2xl sm:leading-(--text-title-line)">
              {needsCount
                ? needsCount === 1
                  ? "1 thing needs you"
                  : `${needsCount} things need you`
                : open.length
                  ? `${open.length} to-do${open.length === 1 ? "" : "s"} left`
                  : workingCount
                    ? "Nothing to do right now"
                    : doneCount
                      ? "All done for today"
                      : "What do you want to get done today?"}
            </h2>
            <p className="mt-1 text-sm text-muted-foreground tabular-nums">
              <time dateTime={day}>
                {new Intl.DateTimeFormat(undefined, {
                  weekday: "long",
                  timeZone: "UTC",
                }).format(labelDate)}
              </time>
              {doneCount > 0 && ` · ${doneCount} of ${total} done`}
            </p>
          </div>
        </header>
      )}
      {bucket === undefined && disabledReason && (
        <p className="mb-3 text-sm text-muted-foreground">{disabledReason}</p>
      )}
      {bucket === undefined && migrationHint?.(day)}
      {attention?.(setHandoff)}
      <Dialog
        open={Boolean(handoff)}
        onOpenChange={(open) => {
          if (!open) setHandoff(undefined);
        }}
      >
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Give to another agent</DialogTitle>
            <DialogDescription>{handoff?.title}</DialogDescription>
          </DialogHeader>
          {handoff && (
            <TodayGiveMenu
              reference={handoff.first_ticket}
              title={handoff.title}
              choices={recipients}
              disabled={Boolean(disabledReason) || giving.pending}
              onChoose={(choice) => {
                if (giving.give(handoff.id, choice, handoff.id))
                  setHandoff(undefined);
              }}
            />
          )}
        </DialogContent>
      </Dialog>
      {Object.entries(giving.attempts)
        .filter(
          ([, attempt]) =>
            attempt.input.earlier_chat && attempt.state === "failed",
        )
        .map(([key, attempt]) => (
          <div key={key} className="flex flex-wrap items-center gap-2 text-sm">
            <p role="alert" className="text-destructive">
              {attempt.error}
            </p>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={() => giving.retry(key)}
            >
              Retry
            </Button>
          </div>
        ))}
      {needsCount > 0 && (
        <h3 className="mb-2 text-(length:--text-reading) leading-(--text-reading-line) font-medium">
          Your to-dos{" "}
          <span className="ms-1 text-ui leading-(--text-ui-line) font-normal text-muted-foreground tabular-nums">
            {open.length}
          </span>
        </h3>
      )}
      <ul aria-label="To-dos">{visible.map(renderRow)}</ul>
      {open.length > visible.length && (
        <Button variant="ghost" size="sm" onClick={() => setHidden(new Set())}>
          Show {open.length - visible.length} more to-dos
        </Button>
      )}
      <TodayComposer
        inputRef={form}
        day={day}
        initialOpen={bucket === undefined && open.length === 0}
        busy={busy}
        disabled={Boolean(disabledReason)}
        onAdd={add}
        onOpenTicket={onOpenTicket}
        giveChoices={giving.pending ? undefined : recipients}
      />
      {suggestions}
      {problem && !problem.row && (
        <p role="alert" className="text-sm text-destructive">
          {problem.message}
        </p>
      )}
      {working}
      {bucket === undefined &&
        !workingCount &&
        !open.length &&
        !needsCount &&
        doneCount > 0 && (
          <TodayPictures
            rows={done}
            completed={completed.map(({ reference }) => reference)}
          />
        )}
      {onSeeTomorrow &&
        !workingCount &&
        !open.length &&
        !needsCount &&
        doneCount > 0 && (
          <Button
            size="sm"
            variant="outline"
            className="mt-4"
            onClick={onSeeTomorrow}
          >
            See tomorrow
          </Button>
        )}
      {doneCount > 0 && (
        <div className="mt-7">
          <button
            type="button"
            className="flex min-h-10 w-full items-center justify-between rounded-sm focus-visible:ring-2 focus-visible:ring-ring"
            aria-expanded={doneOpen}
            onClick={() => setDoneOpen(!doneOpen)}
          >
            <span className="text-(length:--text-reading) leading-(--text-reading-line) font-medium">
              Done{" "}
              <span className="ms-1 text-ui font-normal text-muted-foreground tabular-nums">
                {doneCount}
              </span>
            </span>
            <DesktopIcon
              name={doneOpen ? "ChevronUp" : "ChevronDown"}
              size={14}
            />
          </button>
          {doneOpen && (
            <ul aria-label="Done">
              {done.map(renderRow)}
              {completed.map(({ reference, title, agent }) => (
                <li
                  key={reference}
                  className="flex min-h-10 items-center gap-2 border-b border-border last:border-b-0"
                >
                  <DesktopIcon name="Check" />
                  {onOpenTicket ? (
                    <Button
                      variant="ghost"
                      className="min-w-0 justify-start wrap-anywhere"
                      onClick={() => onOpenTicket(reference)}
                    >
                      {title}
                    </Button>
                  ) : (
                    <span className="wrap-anywhere text-sm">{title}</span>
                  )}
                  {agent && (
                    <span className="text-xs text-muted-foreground">
                      {agent}
                    </span>
                  )}
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
      <div aria-live="polite" aria-atomic="true" className="sr-only">
        {arrival && (
          <span key={arrival.sequence}>
            Added to your to-dos. {arrival.names.join(", ")}
          </span>
        )}
      </div>
    </>
  );
}
