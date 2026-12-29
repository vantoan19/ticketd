import {
  useContext,
  useEffect,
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
import { WaitingGate } from "@/components/ui/waiting";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  todayClient,
  type TodayAction,
  type TodayList,
  type TodayRow,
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
import {
  TodayGiveMenu,
  useTodayRecipients,
  type GiveChoice,
} from "./TodayGivePicker";
import { useTodayGive } from "./use-today-give";
import { TodayComposer } from "./TodayComposer";
import { TodayTodo } from "./TodayTodo";
import { TodayAttention } from "./TodayAttention";
import { useTodayAttention } from "./use-today-attention";
import { TodayPlaces, todayRead, type TodayPlace } from "./today-context";
import "./today.css";

type TodayProps = {
  disabledReason?: string | null;
  projects?: readonly TodayPlace[];
  plans?: readonly TodayPlace[];
  onOpenTicket?: (reference: string) => void;
  onGiveChatToAnotherAgent?: (chat: ChatSummary) => void;
  onOpenRecord?: (target: TodayRecordTarget) => void;
};

export function Today(props: TodayProps) {
  const shellLine = useContext(StatusLineContext);
  const result = useRead(todayRead, null);
  const { value, retry } = result;
  const waiting = useWaitingDelay(result.status === "loading");
  useEffect(() => {
    if (!value?.next_read_ms) return;
    const timer = window.setTimeout(() => void retry(), value.next_read_ms);
    return () => window.clearTimeout(timer);
  }, [value, retry]);
  const content = (
    <div className="today-scroll min-h-0 flex-1 overflow-auto">
      <div className="today-list mx-auto px-4 py-8 sm:px-8 sm:py-10">
        {result.failure && (
          <div
            role="alert"
            className="mb-4 flex flex-wrap items-center gap-2 text-sm"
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
        {result.value ? (
          <TodayPlaces.Provider
            value={{ projects: props.projects, plans: props.plans }}
          >
            <TodayListContent {...props} list={result.value} />
          </TodayPlaces.Provider>
        ) : (
          <WaitingGate when={waiting} label="Reading Today">
            <p className="text-sm text-muted-foreground">Reading Today…</p>
          </WaitingGate>
        )}
      </div>
    </div>
  );
  return (
    <section className="today flex min-h-0 min-w-0 flex-1 flex-col bg-(--surface)">
      <PaneHeader title="Today" icon={<DesktopIcon name="Calendar" />} />
      {shellLine ? content : <StatusLineRegion>{content}</StatusLineRegion>}
    </section>
  );
}

function TodayListContent({
  list,
  disabledReason,
  onOpenTicket,
  onGiveChatToAnotherAgent,
  onOpenRecord,
}: TodayProps & { list: TodayList }) {
  const { day, rows } = list;
  const attention = useTodayAttention(day);
  const giving = useTodayGive();
  const recipients = useTodayRecipients(!disabledReason);
  const [handoff, setHandoff] = useState<ChatSummary>();
  const needsCount =
    attention.rows.length + Number(attention.conflicts.length > 0);
  const open = rows.filter(
    (row) =>
      !row.tick?.done && !attention.occupied.has(row.source.reference ?? ""),
  );
  const done = rows.filter((row) => row.tick?.done);
  const [hidden, setHidden] = useState(
    () =>
      new Set(open.length > 7 ? open.slice(5).map(({ todo }) => todo.id) : []),
  );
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
  const visible = open.filter(({ todo }) => !hidden.has(todo.id));
  const labelDate = new Date(`${day}T12:00:00Z`);
  const total = rows.length;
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
    action: TodayAction,
    notice: string,
    options: {
      row?: string;
      requestId?: string;
      leaves?: boolean;
      batch?: TodayTarget[];
      secondaryAction?: StatusLineAction;
      onSaved?: (row: string) => void;
    } = {},
  ) {
    if (writing.current || disabledReason) return false;
    const requestId = options.requestId ?? crypto.randomUUID();
    const id = options.row;
    writing.current = true;
    setBusy(true);
    setProblem(undefined);
    try {
      const changes = options.batch
        ? await todayClient.addMany(options.batch, { date: day }, requestId)
        : [await todayClient.write(action, requestId)];
      const duplicate =
        action.operation === "add" &&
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
              undo: options.batch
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

  async function add(targets: TodayTarget[], remaining = 0, give?: GiveChoice) {
    const [target] = targets;
    if (!target) return false;
    const key = JSON.stringify(targets);
    const attempt =
      lastAdd.current?.words === key
        ? lastAdd.current
        : { words: key, requestId: crypto.randomUUID() };
    lastAdd.current = attempt;
    const saved = await save(
      { operation: "add", target, day: { date: day } },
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
      (externally_owned && kind === "Done")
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
      { operation: "done", row: id, undo, day: { date: day } },
      undo ? "Back on your to-dos" : "Done",
      {
        row: id,
        leaves: !undo,
        ...(ticket &&
          !undo &&
          kind !== "Done" &&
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
    void save(
      {
        operation: "reorder",
        row: source,
        day,
        ...(from < to ? { after: target } : { before: target }),
      },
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

  function renderRow(row: TodayRow) {
    const {
      todo: { id },
      source,
    } = row;
    const reference = source.reference;
    const attempt = giving.attempts[id];
    const delegatable =
      !row.tick?.done &&
      !source.trashed &&
      !source.missing &&
      !source.archived &&
      (row.todo.target.type === "text" || row.todo.target.kind === "ticket");
    return (
      <TodayTodo
        key={id}
        row={row}
        day={day}
        expanded={expanded === id}
        disabled={Boolean(disabledReason)}
        busy={busy}
        error={problem?.row === id ? problem.message : undefined}
        give={
          delegatable && (
            <TodayGiveMenu
              reference={reference}
              title={source.title}
              choices={recipients}
              disabled={
                Boolean(disabledReason) ||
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
          focusRow(id);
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
        onTomorrow={() =>
          void save(
            { operation: "change", row: id, tomorrow: true },
            "Moved to tomorrow",
            { row: id, leaves: true },
          )
        }
        onLater={() =>
          void save(
            { operation: "change", row: id, day: "later" },
            "Moved to Later",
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
      <header className="mb-6 flex items-center gap-4">
        <span
          className="today-date relative shrink-0 leading-none tabular-nums"
          aria-hidden="true"
        >
          {dateNumber}
          <span
            className="today-date-ink"
            style={{
              clipPath: `inset(${100 - (100 * done.length) / Math.max(1, total)}% 0 0)`,
            }}
          >
            {dateNumber}
          </span>
        </span>
        <div className="min-w-0">
          <h2 className="text-2xl font-semibold">
            {needsCount
              ? needsCount === 1
                ? "1 thing needs you"
                : `${needsCount} things need you`
              : open.length
                ? `${open.length} to-do${open.length === 1 ? "" : "s"} left`
                : done.length
                  ? "All done for today"
                  : "What do you want to get done today?"}
          </h2>
          <p className="text-sm text-muted-foreground">
            <time dateTime={day}>
              {new Intl.DateTimeFormat(undefined, {
                weekday: "long",
                timeZone: "UTC",
              }).format(labelDate)}
            </time>
            {done.length > 0 && ` · ${done.length} of ${total} done`}
          </p>
        </div>
      </header>
      {disabledReason && (
        <p className="mb-3 text-sm text-muted-foreground">{disabledReason}</p>
      )}
      <TodayAttention
        model={attention}
        day={day}
        disabledReason={disabledReason}
        onOpenTicket={onOpenTicket}
        onGiveChatToAnotherAgent={onGiveChatToAnotherAgent ?? setHandoff}
      />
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
        <h3 className="mb-2 text-sm font-medium">
          Your to-dos{" "}
          <span className="ms-1 text-xs text-muted-foreground">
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
        initialOpen={open.length === 0}
        busy={busy}
        disabled={Boolean(disabledReason)}
        onAdd={add}
        giveChoices={giving.pending ? undefined : recipients}
      />
      {problem && !problem.row && (
        <p role="alert" className="text-sm text-destructive">
          {problem.message}
        </p>
      )}
      {done.length > 0 && (
        <div className="mt-7">
          <button
            type="button"
            className="flex min-h-10 w-full items-center justify-between rounded-sm focus-visible:ring-2 focus-visible:ring-ring"
            aria-expanded={doneOpen}
            onClick={() => setDoneOpen(!doneOpen)}
          >
            <span>
              Done{" "}
              <span className="text-sm text-muted-foreground">
                {done.length}
              </span>
            </span>
            <DesktopIcon
              name={doneOpen ? "ChevronUp" : "ChevronDown"}
              size={14}
            />
          </button>
          {doneOpen && <ul aria-label="Done">{done.map(renderRow)}</ul>}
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
