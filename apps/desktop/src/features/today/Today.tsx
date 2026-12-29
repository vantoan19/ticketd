import {
  useContext,
  useEffect,
  useRef,
  useState,
  type FormEvent,
  type KeyboardEvent,
} from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { PaneHeader } from "@/components/ui/list-header";
import { StatusLineRegion } from "@/components/ui/status-line";
import {
  StatusLineContext,
  useStatusLine,
} from "@/components/ui/use-status-line";
import { WaitingGate } from "@/components/ui/waiting";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  todayClient,
  type TodayAction,
  type TodayList,
  type TodayRow,
} from "@/lib/api/today";
import { useWaitingDelay } from "@/lib/waiting";
import { read, useRead, useWrote } from "@/lib/workspace-reads";
import { TodayTodo } from "./TodayTodo";
import type { ChatSummary } from "@/features/chats/client";
import { TodayAttention } from "./TodayAttention";
import { useTodayAttention } from "./use-today-attention";
import "./today.css";

const todayRead = read<null, TodayList>({
  key: "today",
  call: () => todayClient.list(),
  failure: "read Today",
});

type TodayProps = {
  disabledReason?: string | null;
  onOpenTicket?: (reference: string) => void;
  onGiveChatToAnotherAgent?: (chat: ChatSummary) => void;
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
          <TodayListContent {...props} list={result.value} />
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
}: TodayProps & { list: TodayList }) {
  const { day, rows } = list;
  const attention = useTodayAttention(day);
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
  const [input, setInput] = useState("");
  const [problem, setProblem] = useState<{
    row: string | undefined;
    message: string;
  }>();
  const [busy, setBusy] = useState(false);
  const form = useRef<HTMLInputElement>(null);
  const rowButtons = useRef(new Map<string, HTMLButtonElement>());
  const dragSource = useRef<string>(null);
  const lastAdd = useRef<{ words: string; requestId: string }>(null);
  const writing = useRef(false);
  const wrote = useWrote();
  const status = useStatusLine();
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
    options: { row?: string; requestId?: string; leaves?: boolean } = {},
  ) {
    if (writing.current || disabledReason) return false;
    const requestId = options.requestId ?? crypto.randomUUID();
    const id = options.row;
    writing.current = true;
    setBusy(true);
    setProblem(undefined);
    try {
      await todayClient.write(action, requestId);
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
      const undoId = crypto.randomUUID();
      status.show({
        message: notice,
        undo: () => undo(requestId, undoId),
        keyboardUndo: true,
      });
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

  async function add(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const words = input.trim();
    if (!words) return;
    const attempt =
      lastAdd.current?.words === words
        ? lastAdd.current
        : { words, requestId: crypto.randomUUID() };
    lastAdd.current = attempt;
    if (
      await save(
        {
          operation: "add",
          target: { type: "text", words },
          day: { date: day },
        },
        `Added to your to-dos. ${words}`,
        { requestId: attempt.requestId },
      )
    ) {
      lastAdd.current = null;
      setInput((draft) => (draft.trim() === words ? "" : draft));
    }
  }

  function tick(row: TodayRow) {
    const undo = Boolean(row.tick?.done);
    const id = row.todo.id;
    void save(
      { operation: "done", row: id, undo, day: { date: day } },
      undo ? "Back on your to-dos" : "Done",
      { row: id, leaves: !undo },
    );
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
      tick(row);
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
    return (
      <TodayTodo
        key={id}
        row={row}
        day={day}
        expanded={expanded === id}
        disabled={Boolean(disabledReason)}
        busy={busy}
        error={problem?.row === id ? problem.message : undefined}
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
        onTick={() => tick(row)}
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
        onOpenTicket={
          reference && !source.missing && onOpenTicket
            ? () => onOpenTicket(reference)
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
          className="today-date relative shrink-0 text-5xl leading-none tabular-nums"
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
        onGiveChatToAnotherAgent={onGiveChatToAnotherAgent}
      />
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
      <form
        className="flex min-h-11 items-center gap-3"
        onSubmit={(event) => void add(event)}
      >
        <Button
          type="submit"
          variant="ghost"
          size="icon-sm"
          aria-label="Add to-dos"
          disabled={busy || !input.trim() || Boolean(disabledReason)}
        >
          <DesktopIcon name="Plus" size={14} />
        </Button>
        <input
          ref={form}
          className="min-w-0 flex-1 rounded-sm bg-transparent py-2 text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring"
          aria-label="Add a to-do"
          placeholder="Add a to-do"
          value={input}
          disabled={Boolean(disabledReason)}
          maxLength={2000}
          onChange={(event) => setInput(event.target.value)}
        />
      </form>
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
