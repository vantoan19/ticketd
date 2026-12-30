import { useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { ContextMenuItem } from "@/components/ui/context-menu";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useStatusLine } from "@/components/ui/use-status-line";
import { formatTime } from "@/lib/format";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  todayClient,
  type TodayPastDay,
  type TodayUpcomingDay,
  type TodayRecordTarget,
  type TodayTarget,
} from "@/lib/api/today";
import { TodayTicketCopy } from "./TodayTicketCopy";
import { TodayPictures } from "./TodayPictures";
import { formatDate, nextDate } from "./today-date";
import {
  pagedRead,
  read,
  usePagedRead,
  useRead,
  useWrote,
} from "@/lib/workspace-reads";

const upcomingRead = read({
  key: "today.upcoming",
  call: (day: string) => todayClient.upcoming(day),
  failure: "read Upcoming",
});
const pastRead = pagedRead({
  key: "today.past",
  call: async (day: string, offset) => {
    const limit = offset ? 7 : 3;
    const days = await todayClient.past(day, offset, limit + 1);
    return {
      days: days.slice(0, limit),
      next: days.length > limit ? offset + limit : null,
    };
  },
  next: (page) => page.next,
  join: (pages) => pages.flatMap((page) => page.days),
  failure: "read Past",
  more: "read older days",
});

function DayHeading({
  day,
  title,
  count,
  children,
}: {
  day?: string;
  title: string;
  count?: number;
  children: ReactNode;
}) {
  return (
    <section className="today-day border-b border-border py-7 first:pt-0 last:border-b-0">
      {day && (
        <time
          aria-label={formatDate(day, { dateStyle: "full" })}
          dateTime={day}
          className="today-date relative leading-none tabular-nums"
        >
          {formatDate(day, { day: "numeric" })}
          {count !== undefined && (
            <span className="today-date-ink" aria-hidden="true">
              {formatDate(day, { day: "numeric" })}
            </span>
          )}
        </time>
      )}
      <div className="min-w-0">
        <h2 className="mb-1 text-sm font-medium">
          {title}
          {count !== undefined && (
            <span className="ms-2 text-xs font-normal text-muted-foreground">
              {count} done
            </span>
          )}
        </h2>
        {children}
      </div>
    </section>
  );
}

function DaysFailure({
  sentence,
  retry,
}: {
  sentence: string;
  retry: () => void;
}) {
  return (
    <div
      role="alert"
      className="mb-4 flex flex-wrap items-center gap-2 text-sm"
    >
      <p>{sentence}</p>
      <Button variant="outline" size="sm" onClick={retry}>
        Retry
      </Button>
    </div>
  );
}

export function UpcomingDays({
  day,
  onOpenAutomation,
  children,
}: {
  day: string;
  onOpenAutomation: ((id: string) => void) | undefined;
  children: (group: TodayUpcomingDay) => ReactNode;
}) {
  const result = useRead(upcomingRead, day);
  return (
    <>
      {result.failure && (
        <DaysFailure
          sentence={result.failure.sentence}
          retry={() => void result.retry()}
        />
      )}
      {result.value?.map((group) => {
        const date =
          typeof group.bucket === "object" ? group.bucket.date : undefined;
        const title =
          date === undefined
            ? "Later"
            : date === nextDate(day)
              ? "Tomorrow"
              : formatDate(
                  date,
                  date > nextDate(day, 5)
                    ? { weekday: "long", month: "long", day: "numeric" }
                    : { weekday: "long" },
                );
        return (
          <DayHeading
            key={date ?? "later"}
            {...(date && { day: date })}
            title={title}
          >
            {group.runs.length > 0 && (
              <ul aria-label="Scheduled Automations">
                {group.runs.map((run) => (
                  <li
                    className="today-row-main border-b border-border"
                    key={run.id}
                  >
                    <DesktopIcon name="Calendar" size={16} />
                    <div className="min-w-0 py-2 text-sm">
                      <p className="wrap-anywhere">{run.name}</p>
                      <p className="text-xs text-muted-foreground">
                        Starts at{" "}
                        {formatTime(new Date(`2000-01-15T${run.time}`))}
                      </p>
                    </div>
                    {onOpenAutomation && (
                      <Button
                        variant="ghost"
                        size="sm"
                        onClick={() => onOpenAutomation(run.id)}
                      >
                        Open Automation
                      </Button>
                    )}
                  </li>
                ))}
              </ul>
            )}
            {children(group)}
          </DayHeading>
        );
      })}
    </>
  );
}

type PastProps = {
  day: string;
  disabledReason?: string | null;
  onOpenTicket?: (reference: string) => void;
  onOpenRecord?: (target: TodayRecordTarget) => void;
};

export function PastDays(props: PastProps) {
  const { day } = props;
  const result = usePagedRead(pastRead, day);
  return (
    <>
      {result.failure && (
        <DaysFailure
          sentence={result.failure.sentence}
          retry={() => void result.retry()}
        />
      )}
      {result.value?.length === 0 && (
        <p className="text-sm text-muted-foreground">
          What you finish each day will appear here.
        </p>
      )}
      {result.value?.map((group) => (
        <PastDay key={group.day} {...props} group={group} />
      ))}
      {result.more && (
        <Button
          variant="ghost"
          disabled={result.loadingMore}
          onClick={result.showMore}
        >
          Show 7 more days
        </Button>
      )}
    </>
  );
}

function PastDay({
  group,
  day,
  disabledReason,
  onOpenTicket,
  onOpenRecord,
}: PastProps & { group: TodayPastDay }) {
  const [expanded, setExpanded] = useState(false);
  const [error, setError] = useState<string>();
  const [busy, setBusy] = useState(false);
  const status = useStatusLine();
  const wrote = useWrote();
  const completed = group.completed_tickets ?? [];
  const records = [
    ...group.rows.map(({ todo, source }) => {
      const { target } = todo;
      const { reference } = source;
      const open =
        source.missing || source.trashed || target.type !== "record"
          ? undefined
          : reference && onOpenTicket
            ? () => onOpenTicket(reference)
            : onOpenRecord
              ? () => onOpenRecord(target)
              : undefined;
      return {
        id: todo.id,
        reference,
        target,
        title: source.title,
        note: todo.note,
        agent: todo.delegation?.agent_label,
        open,
      };
    }),
    ...completed.map(({ reference, title, agent }) => ({
      id: reference,
      reference,
      target: { type: "record", kind: "ticket", id: reference } as const,
      title,
      note: null,
      agent,
      open: onOpenTicket ? () => onOpenTicket(reference) : undefined,
    })),
  ];
  const rows = expanded ? records : records.slice(0, 5);

  async function add(target: TodayTarget, note: string | null) {
    const requestId = crypto.randomUUID();
    setBusy(true);
    setError(undefined);
    try {
      await todayClient.write(
        {
          operation: "add",
          target,
          day: { date: day },
          ...(target.type === "text" && note && { note }),
        },
        requestId,
      );
      await wrote();
      status.show({
        message: "Added to your to-dos",
        keyboardUndo: true,
        undo: async () => {
          await todayClient.write({ operation: "undo", request_id: requestId });
          await wrote();
        },
      });
    } catch (reason) {
      const failure = describeFailure(reason, "add to Today");
      setError(`${failure.title}. ${failure.sentence}`);
    } finally {
      setBusy(false);
    }
  }

  return (
    <DayHeading
      day={group.day}
      title={
        group.day === nextDate(day, -1)
          ? "Yesterday"
          : formatDate(group.day, {
              weekday: "long",
              month: "short",
              day: "numeric",
            })
      }
      count={records.length}
    >
      <TodayPictures
        rows={group.rows}
        completed={completed.map(({ reference }) => reference)}
        expanded={expanded}
      />
      <ul aria-label="Done">
        {rows.map(({ id, reference, target, title, note, agent, open }) => {
          return (
            <ContextMenuTarget
              key={id}
              label={`${title} actions`}
              menu={() => (
                <>
                  {open && reference && (
                    <ContextMenuItem onSelect={open}>
                      Open ticket
                    </ContextMenuItem>
                  )}
                  <ContextMenuItem
                    disabled={Boolean(disabledReason) || busy}
                    onSelect={() => void add(target, note)}
                  >
                    Add to Today
                  </ContextMenuItem>
                  {reference && (
                    <TodayTicketCopy reference={reference} title={title} />
                  )}
                </>
              )}
            >
              <li className="today-row-main border-b border-border last:border-b-0">
                <DesktopIcon name="Check" size={16} />
                <button
                  type="button"
                  className="min-w-0 rounded-sm py-2 text-left text-sm wrap-anywhere focus-visible:ring-2 focus-visible:ring-ring"
                  onClick={open}
                >
                  {title}
                </button>
                {agent && (
                  <span className="text-xs text-muted-foreground">{agent}</span>
                )}
              </li>
            </ContextMenuTarget>
          );
        })}
      </ul>
      {records.length > 5 && (
        <Button
          variant="ghost"
          size="sm"
          aria-expanded={expanded}
          onClick={() => setExpanded(!expanded)}
        >
          {expanded ? "Show less" : `Show ${records.length - 5} more`}
        </Button>
      )}
      {error && (
        <p role="alert" className="text-sm text-destructive">
          {error}
        </p>
      )}
    </DayHeading>
  );
}
