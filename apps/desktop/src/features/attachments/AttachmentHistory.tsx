import { useEffect, useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { WaitingGate } from "@/components/ui/waiting";
import { describeFailure } from "@/lib/api/describe-failure";
import { attachments, type AttachmentRevision } from "@/lib/api/attachments";
import { useWaitingDelay } from "@/lib/waiting";
import { FileCompareButton, type FileVersionPair } from "./CompareFileVersions";

export function HistoryTabs({
  showingHistory,
  onChange,
  focusSelected,
}: {
  showingHistory: boolean;
  onChange: (showHistory: boolean) => void;
  focusSelected?: ((tab: HTMLButtonElement | null) => void) | undefined;
}) {
  return (
    <div
      className="attachment-history-tabs"
      role="tablist"
      aria-label="Side panel"
      onKeyDown={(event) => {
        const next =
          event.key === "Home"
            ? true
            : event.key === "End"
              ? false
              : ["ArrowLeft", "ArrowRight"].includes(event.key)
                ? !showingHistory
                : showingHistory;
        if (next !== showingHistory) {
          event.preventDefault();
          onChange(next);
        }
      }}
    >
      <Button
        ref={showingHistory ? focusSelected : undefined}
        variant="ghost"
        size="compact"
        role="tab"
        tabIndex={showingHistory ? 0 : -1}
        aria-selected={showingHistory}
        onClick={() => !showingHistory && onChange(true)}
      >
        History
      </Button>
      <Button
        ref={showingHistory ? undefined : focusSelected}
        variant="ghost"
        size="compact"
        role="tab"
        tabIndex={showingHistory ? -1 : 0}
        aria-selected={!showingHistory}
        onClick={() => showingHistory && onChange(false)}
      >
        Details
      </Button>
    </div>
  );
}

const clockTime = new Intl.DateTimeFormat(undefined, { timeStyle: "short" });
const calendarDay = new Intl.DateTimeFormat(undefined, {
  day: "numeric",
  month: "short",
  year: "numeric",
});
const gapDate = new Intl.DateTimeFormat(undefined, {
  day: "numeric",
  month: "short",
});
const monthName = new Intl.DateTimeFormat(undefined, { month: "long" });

function savedDate(revision: AttachmentRevision) {
  if (!revision.saved_at) return undefined;
  const date = new Date(revision.saved_at);
  return Number.isFinite(date.getTime()) ? date : undefined;
}

function dayOf(revision: AttachmentRevision, today: Date, yesterday: Date) {
  const date = savedDate(revision);
  if (!date) return "Earlier";
  if (date.toDateString() === today.toDateString()) return "Today";
  if (date.toDateString() === yesterday.toDateString()) return "Yesterday";
  return (
    date.getFullYear() === today.getFullYear() ? gapDate : calendarDay
  ).format(date);
}

type TimelineRow =
  | { kind: "version"; revision: AttachmentRevision }
  | {
      kind: "gap" | "older";
      revisions: [AttachmentRevision, ...AttachmentRevision[]];
      month: string | undefined;
    };

function timeline(
  revisions: AttachmentRevision[],
  yesterday: Date,
): TimelineRow[] {
  const rows: TimelineRow[] = [];
  const long = revisions.length > 8;
  for (const revision of revisions) {
    const date = savedDate(revision);
    const month = date && [date.getFullYear(), date.getMonth()].join("-");
    const kind =
      revision.expired_at && !revision.current && !revision.label
        ? "gap"
        : long &&
            !revision.current &&
            !revision.label &&
            date &&
            date < yesterday
          ? "older"
          : "version";
    if (kind === "version") {
      rows.push({ kind, revision });
      continue;
    }
    const previous = rows.at(-1);
    if (previous?.kind === kind && (kind === "gap" || month === previous.month))
      previous.revisions.push(revision);
    else rows.push({ kind, month, revisions: [revision] });
  }
  return rows;
}

function rangeLabel(revisions: AttachmentRevision[], wholeMonth: boolean) {
  const dates = revisions.flatMap((revision) => savedDate(revision) ?? []);
  dates.sort((a, b) => a.getTime() - b.getTime());
  const start = dates[0];
  const end = dates.at(-1);
  if (!start || !end) return "Earlier";
  const now = new Date();
  if (wholeMonth && end.getFullYear() === now.getFullYear())
    return monthName.format(end);
  const dateFormat =
    start.getFullYear() === now.getFullYear() &&
    end.getFullYear() === now.getFullYear()
      ? gapDate
      : calendarDay;
  return dateFormat.formatRange(start, end);
}

type SelectVersion = (revision: AttachmentRevision) => void;

function HistoryEntry({
  revision,
  heading,
  original,
  selected,
  onSelect,
}: {
  revision: AttachmentRevision;
  heading: string | undefined;
  original: boolean;
  selected: string | undefined;
  onSelect: SelectVersion;
}) {
  const date = savedDate(revision);
  const time = date && clockTime.format(date);
  const label = revision.current
    ? "Current version"
    : (revision.label ?? (original ? "Original upload" : (time ?? "Revision")));
  const icon = revision.current
    ? "Circle"
    : revision.label
      ? "Bookmark"
      : "History";
  return (
    <div className="attachment-history-entry">
      {heading && (
        <h3 className="attachment-history-day text-xs text-muted-foreground">
          {heading}
        </h3>
      )}
      <Button
        variant="ghost"
        aria-pressed={
          revision.id === selected ||
          (selected === undefined && revision.current)
        }
        onClick={() => onSelect(revision)}
      >
        <DesktopIcon name={icon} data-icon="inline-start" />
        <span>
          <span>{label}</span>
          {!!revision.merged_source?.tags.length && (
            <span className="text-xs text-muted-foreground">
              Original tags · {revision.merged_source.tags.join(", ")}
            </span>
          )}
          <span className="text-xs text-muted-foreground">
            {[
              revision.current && original && "Original upload",
              revision.current && revision.label,
              revision.author,
              (revision.current || revision.label) && time,
              original &&
                !revision.current &&
                !revision.label &&
                date &&
                gapDate.format(date),
            ]
              .filter(Boolean)
              .join(" · ")}
          </span>
        </span>
      </Button>
    </div>
  );
}

function OlderHistory({
  attachmentId,
  revisions,
  selected,
  onSelect,
}: {
  attachmentId: string;
  revisions: AttachmentRevision[];
  selected: string | undefined;
  onSelect: SelectVersion;
}) {
  const [open, setOpen] = useState(() =>
    revisions.some((revision) => revision.id === selected),
  );
  return (
    <div className="attachment-history-entry attachment-history-month">
      <Button
        variant="ghost"
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
      >
        <span className="grow">
          <span>{rangeLabel(revisions, true)}</span>
          <span className="text-xs text-muted-foreground">
            {revisions.length === 1
              ? "1 version"
              : `${revisions.length} versions`}
          </span>
        </span>
        <DesktopIcon name="ChevronRight" data-icon="inline-end" />
      </Button>
      {open && (
        <div className="attachment-history-folded">
          {revisions.map((revision) => (
            <HistoryEntry
              key={revision.id}
              revision={revision}
              heading={undefined}
              original={revision.id === attachmentId}
              selected={selected}
              onSelect={onSelect}
            />
          ))}
        </div>
      )}
    </div>
  );
}

type Result =
  | { items: AttachmentRevision[] }
  | { failure: ReturnType<typeof describeFailure> };

export function AttachmentHistory({
  id,
  attempt,
  locator,
  selected,
  onSelect,
  onDetails,
  focusSelected,
  keep,
  restore,
  onCompare,
  comparing,
}: {
  id: string;
  attempt: number;
  locator?: string;
  selected: string | undefined;
  onSelect: SelectVersion;
  onDetails?: () => void;
  focusSelected?: ((tab: HTMLButtonElement | null) => void) | undefined;
  keep?:
    | {
        onOpen: (button: HTMLButtonElement) => void;
        pending: boolean;
        expanded: boolean;
      }
    | undefined;
  onCompare?:
    ((pair: FileVersionPair, anchor: HTMLButtonElement) => void) | undefined;
  comparing?: boolean | undefined;
  restore?: { onRestore: () => void; pending: boolean } | undefined;
}) {
  const [retry, setRetry] = useState(0);
  const [result, setResult] = useState<{
    id: string;
    attempt: number;
    locator: string | undefined;
    retry: number;
    outcome: Result;
    saved?: AttachmentRevision[] | undefined;
  }>();
  useEffect(() => {
    let ignore = false;
    void attachments.history(id).then(
      (items) => {
        if (!ignore) {
          setResult({
            id,
            attempt,
            locator,
            retry,
            outcome: { items },
            saved: items,
          });
        }
      },
      (error: unknown) => {
        if (!ignore) {
          const failure = describeFailure(error, "read file history");
          setResult((prev) => ({
            id,
            attempt,
            locator,
            retry,
            outcome: { failure },
            saved: prev?.id === id ? prev.saved : undefined,
          }));
        }
      },
    );
    return () => {
      ignore = true;
    };
  }, [id, attempt, locator, retry]);

  const latest =
    result?.id === id &&
    result.attempt === attempt &&
    result.locator === locator &&
    result.retry === retry
      ? result.outcome
      : undefined;
  const saved = result?.id === id ? result.saved : undefined;
  const showPlaceholders = useWaitingDelay(
    !latest && saved === undefined,
    `${id}:${attempt}:${retry}`,
  );
  const today = new Date();
  const yesterday = new Date(
    today.getFullYear(),
    today.getMonth(),
    today.getDate() - 1,
  );
  const items = saved ?? [];
  const rows = timeline(items, yesterday);
  const picked = items.find((item) => item.id === selected);
  const current =
    latest && "items" in latest
      ? latest.items.find((item) => item.current && !item.expired_at)
      : undefined;
  const pair =
    picked && current && !picked.expired_at && picked.id !== current.id
      ? { before: picked, now: current }
      : undefined;
  const replaced = picked?.replaced_at && Date.parse(picked.replaced_at);
  const expiry =
    replaced && Number.isFinite(replaced)
      ? gapDate.format(new Date(replaced + 30 * 24 * 60 * 60 * 1000))
      : undefined;
  const hasSelectedActions = selected !== undefined && Boolean(keep || restore);

  return (
    <aside
      className="attachment-preview-details attachment-history"
      aria-label="File history"
    >
      <div className="attachment-history-heading">
        {onDetails ? (
          <HistoryTabs
            showingHistory
            focusSelected={focusSelected}
            onChange={(show) => {
              if (!show) onDetails();
            }}
          />
        ) : (
          <h3 className="text-sm font-medium">History</h3>
        )}
      </div>
      <nav
        className="attachment-history-scroll q-scroll"
        aria-label="Versions"
        aria-busy={!latest}
      >
        <WaitingGate when={showPlaceholders}>
          <div
            className="attachment-history-loading"
            role="status"
            aria-label="Loading versions"
          >
            {[1, 2, 3, 4].map((row) => (
              <div key={row} aria-hidden="true">
                <span />
                <span />
              </div>
            ))}
          </div>
        </WaitingGate>
        {latest && "failure" in latest && (
          <div className="attachment-history-failure">
            <FailureAlert
              size="compact"
              failure={{ ...latest.failure, title: "Couldn’t load versions" }}
            />
            <Button
              variant="outline"
              size="compact"
              onClick={() => setRetry((count) => count + 1)}
            >
              Retry
            </Button>
          </div>
        )}
        {rows.map((row, index) => {
          const previous = rows[index - 1];
          const day =
            row.kind === "version"
              ? dayOf(row.revision, today, yesterday)
              : "Earlier";
          const previousDay =
            previous?.kind === "version"
              ? dayOf(previous.revision, today, yesterday)
              : previous && "Earlier";
          if (row.kind === "version") {
            return (
              <HistoryEntry
                key={row.revision.id}
                revision={row.revision}
                heading={day === previousDay ? undefined : day}
                original={row.revision.id === id}
                selected={selected}
                onSelect={onSelect}
              />
            );
          }
          return (
            <div key={row.revisions[0].id}>
              {row.kind === "gap" && day !== previousDay && (
                <h3 className="attachment-history-day text-xs text-muted-foreground">
                  {day}
                </h3>
              )}
              {row.kind === "gap" ? (
                <div className="attachment-history-gap text-muted-foreground">
                  <DesktopIcon name="Minus" size={16} />
                  <span>
                    <span>{rangeLabel(row.revisions, false)}</span>
                    <span className="text-xs">
                      {row.revisions.length === 1
                        ? "1 revision expired"
                        : row.revisions.length + " revisions expired"}
                    </span>
                  </span>
                </div>
              ) : (
                <OlderHistory
                  attachmentId={id}
                  revisions={row.revisions}
                  selected={selected}
                  onSelect={onSelect}
                />
              )}
            </div>
          );
        })}
        {latest && "items" in latest && items.length <= 1 && (
          <p className="attachment-history-empty text-sm text-muted-foreground">
            Earlier versions appear here after you replace the file.
          </p>
        )}
      </nav>
      {(items.length > 1 || hasSelectedActions) && (
        <footer className="attachment-history-footer text-muted-foreground">
          <p>
            {restore
              ? [
                  picked && !picked.label && expiry && `Expires ${expiry}.`,
                  "Restoring adds a new version; nothing is lost.",
                ]
                  .filter(Boolean)
                  .join(" ")
              : "Unmarked revisions expire 30 days after replacement."}
          </p>
          {(keep || restore || (pair && onCompare)) && (
            <div>
              {pair && onCompare && (
                <FileCompareButton
                  pressed={Boolean(comparing)}
                  onClick={(event) => onCompare(pair, event.currentTarget)}
                />
              )}
              {keep && (
                <Button
                  variant="ghost"
                  size="compact"
                  aria-haspopup="dialog"
                  aria-expanded={keep.expanded}
                  disabled={keep.pending}
                  onClick={(event) => keep.onOpen(event.currentTarget)}
                >
                  Keep this version…
                </Button>
              )}
              {restore && (
                <Button
                  size="compact"
                  disabled={restore.pending}
                  onClick={restore.onRestore}
                >
                  Restore
                </Button>
              )}
            </div>
          )}
        </footer>
      )}
    </aside>
  );
}
