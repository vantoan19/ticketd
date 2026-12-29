import type { PlaceStore } from "@/app/navigation";
import { useSources } from "@/features/settings/sources/use-sources";
import { StatusLineRegion } from "@/components/ui/status-line";
import { StatusLineContext } from "@/components/ui/use-status-line";
import { useStickyGroupHeadings } from "@/components/ui/use-sticky-group-headings";
import { WaitingGate } from "@/components/ui/waiting";
import { useWaitingDelay } from "@/lib/waiting";
import { onInboxAction } from "./inbox-commands";
import { useInboxAction } from "./use-inbox-action";
import { editingBlockedReason, useWorkspaceState } from "@/lib/workspace-state";
import {
  useInboxTriage,
  triageId,
  type TriageSelection,
} from "./inbox-triage-context";
import type { Attention } from "./use-inbox-attention";
import {
  matchesShortcut,
  shortcutLabel,
  ariaKeyShortcuts,
} from "@/lib/shortcuts";
import { emptyCopy } from "@/lib/empty-copy";
import { GROUPED_CONFLICTS } from "@/features/sync/sync-status";
import {
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import {
  ArrowUpRight,
  Check,
  CheckCheck,
  Circle,
  Clock,
  Copy,
  Eye,
  FileExclamationPoint,
  GitCompare,
  Link2,
  Mail,
  MailOpen,
  MessageSquare,
  Sunrise,
  Workflow,
} from "@/lib/icons";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { useMenuParts } from "@/components/ui/menu-parts";
import { useCopyText } from "@/components/ui/use-copy-text";
import { Pager } from "@/components/ui/pager";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { EmptyState } from "@/components/ui/empty-state";
import { IconButton } from "@/components/ui/icon-button";
import { PaneHeader } from "@/components/ui/list-header";
import { StatusDot } from "@/components/ui/status-dot";
import { Tooltip } from "@/components/ui/tooltip";
import { automationsClient } from "@/features/automations/client";
import { RunNavigation } from "@/features/automations/navigation";
import { DocumentNavigation } from "@/features/documents/navigation";
import { AttachmentPreview } from "@/features/attachments/AttachmentPreview";
import { Time } from "@/components/ui/time";
import { formatTime, plural } from "@/lib/format";
import { useNow } from "@/lib/use-now";
import { inboxClient } from "@/lib/api/inbox";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { StatusIcon } from "./StatusIcon";
import { progressBrief } from "./progress-brief";
import {
  entryNoun,
  attentionGroup,
  needsYou,
  snoozeChoices,
  snoozeInstant,
  summarize,
  type Entry,
  type SnoozeChoice,
} from "./inboxModel";
import "./inbox.css";
import { EntrySlot, UnreadDot } from "./inbox-motion";
import { useHeldArrivals, useNewEntries } from "./inbox-arrivals";
import { Reference } from "@/components/ui/reference";
import { ChatStatus } from "@/features/chats/ChatStatus";
import { ConflictReview } from "@/features/sync-review/ConflictReview";
import {
  fromConflict,
  useSyncEntries,
  type SyncEntry,
} from "@/features/sync-review/inbox-entries";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { LoadingRows } from "@/components/ui/loading-rows";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { syncReview, type ConflictSummary } from "@/lib/sync-review-api";

import { InboxAttentionProvider } from "./inbox-attention";
import { useInboxAttention } from "./use-inbox-attention";
import { useChatClient, type ChatSummary } from "@/features/chats/client";
import { useChatRequests } from "@/features/chats/use-chats";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useEditingHarness } from "@/features/chats/editing-harness";
import { Count } from "@/components/ui/count";
const PAGE_SIZE = 50;
const MARK_BATCH = 100;

/** Reminders and runs each ask for their own action, so they keep their row. */
const foldable = (entry: Entry) =>
  entry.kind !== "reminder" && entry.kind !== "automation_run";

/**
 * Updates as rows, newest first. Several updates on one Ticket in one group
 * share a row, led by the newest, which stands for all of them.
 */
function foldRows(updates: readonly Entry[], now: Date): Entry[][] {
  const rows: Entry[][] = [];
  const shared = new Map<string, Entry[]>();
  for (const entry of [...updates].sort((a, b) =>
    b.timestamp.localeCompare(a.timestamp),
  )) {
    const key = `${attentionGroup(entry, now)} ${entry.reference}`;
    const row = foldable(entry) ? shared.get(key) : undefined;
    if (row) {
      row.push(entry);
      continue;
    }
    rows.push([entry]);
    if (foldable(entry)) shared.set(key, rows.at(-1)!);
  }
  return rows;
}

function EntryIcon({ entry }: { entry: Entry }) {
  const editingHarness = useEditingHarness();
  if (entry.kind === "reminder") return <DesktopIcon name="AlarmClock" />;
  if (entry.kind === "activity") {
    const harness = editingHarness(entry.editing_agent);
    return harness ? (
      <HarnessMark
        harness={harness}
        name={entry.editing_agent ?? ""}
        decorative
      />
    ) : (
      <MessageSquare aria-hidden="true" />
    );
  }
  if (entry.kind === "automation_run") return <Workflow aria-hidden="true" />;
  if (entry.kind === "status")
    return (
      <StatusIcon
        status={entry.to_value}
        own={entry.to_project_status}
        decorative
      />
    );
  return entry.kind.startsWith("relationship:") ||
    entry.kind === "parent" ||
    entry.kind === "dependency" ? (
    <Link2 aria-hidden="true" />
  ) : (
    <Circle aria-hidden="true" />
  );
}

function SnoozeButton({
  label,
  disabledReason,
  ...props
}: React.ComponentProps<typeof Button> & {
  label: string;
  disabledReason?: string | null | undefined;
}) {
  return (
    <Tooltip
      content={
        disabledReason ??
        (label === "Snooze"
          ? "Snooze this reminder"
          : "Remind me on this Ticket")
      }
      shortcut={shortcutLabel("inbox-remind")}
    >
      <Button
        variant="ghost"
        size="compact"
        aria-keyshortcuts={ariaKeyShortcuts("inbox-remind")}
        {...props}
      >
        <DesktopIcon name="Clock" size={14} />
        {label}
        <ButtonKeyHint>{shortcutLabel("inbox-remind")}</ButtonKeyHint>
      </Button>
    </Tooltip>
  );
}

/** Snooze is a menu whose rows say when the reminder comes back (list I-03). */
export function Snooze({
  entry,
  snooze,
  openRequest,
  label,
  disabled = false,
  disabledReason,
}: {
  entry: Pick<Entry, "reference">;
  label?: string;
  disabled?: boolean;
  disabledReason?: string | null | undefined;
  snooze: (choice: SnoozeChoice) => Promise<void>;
  /** Bumped by H on the row, to open the menu from the keyboard. */
  openRequest: number;
}) {
  const [open, setOpen] = useState(false);
  const [seen, setSeen] = useState(openRequest);
  if (seen !== openRequest) {
    setSeen(openRequest);
    setOpen(true);
  }
  const now = new Date();
  return (
    <DropdownMenu open={open} onOpenChange={setOpen}>
      <DropdownMenuTrigger asChild>
        {label ? (
          <SnoozeButton
            label={label}
            disabled={disabled}
            disabledReason={disabledReason}
          />
        ) : (
          <IconButton
            disabled={disabled}
            label={`Snooze reminder for ${entry.reference}`}
            tooltipSide="top"
            aria-keyshortcuts="H"
          >
            <Clock />
          </IconButton>
        )}
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" aria-label="Snooze until">
        <DropdownMenuLabel>Snooze until</DropdownMenuLabel>
        <DropdownMenuSeparator />
        {snoozeChoices.map((choice) => (
          <DropdownMenuItem
            key={choice.value}
            disabled={disabled}
            onSelect={() => void snooze(choice.value)}
          >
            <Clock aria-hidden="true" />
            {choice.label}
            <span className="inbox-snooze-time">
              {formatTime(new Date(snoozeInstant(choice.value, now)))}
            </span>
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** An Inbox row's right-click menu: Open, mark, Snooze (reminders), Copy reference. */
function InboxRowMenu({
  reference,
  read,
  opens,
  disabledReason,
  onOpen,
  onMark,
  onSnooze,
  onDismiss,
}: {
  reference: string | null;
  read: boolean;
  opens: boolean;
  disabledReason: string | null | undefined;
  onOpen: () => void;
  onMark: () => void;
  onSnooze: ((choice: SnoozeChoice) => void) | undefined;
  onDismiss: (() => void) | undefined;
}) {
  const { Item, Separator, Shortcut, Meta, Sub, SubTrigger, SubContent } =
    useMenuParts();
  const reason = disabledReason ?? undefined;
  const now = new Date();
  return (
    <>
      {opens && (
        <Item onSelect={onOpen}>
          <ArrowUpRight aria-hidden="true" />
          Open
          <Shortcut>↵</Shortcut>
        </Item>
      )}
      <Item
        disabled={!!disabledReason}
        {...(reason && { reason })}
        onSelect={onMark}
      >
        {read ? <Mail aria-hidden="true" /> : <MailOpen aria-hidden="true" />}
        {read ? "Mark as unread" : "Mark as read"}
        <Shortcut>{shortcutLabel("inbox-read")}</Shortcut>
      </Item>
      {onSnooze && (
        <Sub>
          <SubTrigger disabled={!!disabledReason}>
            <Clock aria-hidden="true" />
            Snooze
            <Shortcut>{shortcutLabel("inbox-remind")}</Shortcut>
          </SubTrigger>
          <SubContent>
            {snoozeChoices.map((choice) => (
              <Item key={choice.value} onSelect={() => onSnooze(choice.value)}>
                {choice.value === "tomorrow" ? (
                  <Sunrise aria-hidden="true" />
                ) : (
                  <Clock aria-hidden="true" />
                )}
                {choice.label}
                <Meta>
                  {formatTime(new Date(snoozeInstant(choice.value, now)))}
                </Meta>
              </Item>
            ))}
          </SubContent>
        </Sub>
      )}
      {onDismiss && (
        <Item disabled={!!disabledReason} onSelect={onDismiss}>
          Dismiss
        </Item>
      )}
      {reference && (
        <>
          <Separator />
          <InboxCopyItem reference={reference} />
        </>
      )}
    </>
  );
}

function InboxCopyItem({ reference }: { reference: string }) {
  const { Item } = useMenuParts();
  const copy = useCopyText();
  return (
    <Item onSelect={() => copy("reference", reference)}>
      <Copy aria-hidden="true" />
      Copy reference
    </Item>
  );
}

/**
 * One Inbox row, in the triage row anatomy (S08): unread dot, kind icon,
 * mono Reference and title; the summary on line two; the relative time at
 * the end, with the exact time in its tooltip. Actions overlay the time on
 * hover or focus. E marks the focused row read or unread; H snoozes it.
 */
function InboxRow({
  reference,
  title,
  summary,
  icon,
  read,
  timestamp,
  current,
  markLabel,
  onOpen,
  onMark,
  snooze,
  onSnooze,
  disabledReason,
  arriving = false,
  opens = true,
  wrap = false,
  more = 0,
  action,
  onDismiss,
}: {
  reference: string | null;
  title: React.ReactNode;
  summary: React.ReactNode;
  icon: React.ReactNode;
  read: boolean;
  timestamp: string;
  current: boolean;
  markLabel: string;
  onOpen: () => void;
  onMark: () => void;
  disabledReason?: string | null;
  snooze?: (openRequest: number) => React.ReactNode;
  /** Snoozes the row from its right-click menu; set only for a reminder. */
  onSnooze?: (choice: SnoozeChoice) => void;
  /** A new entry opens its space; one already shown just renders. */
  arriving?: boolean;
  /**
   * False for an entry with nothing to open: it does not look or act
   * clickable, though it still takes focus so E marks it.
   */
  opens?: boolean;
  /** The summary wraps instead of being cut, for one naming a file path. */
  wrap?: boolean;
  /** Older updates on the same Ticket that this row also stands for. */
  more?: number;
  action?: React.ReactNode;
  onDismiss?: () => void;
}) {
  const [snoozeRequest, setSnoozeRequest] = useState(0);
  return (
    <EntrySlot arriving={arriving}>
      <ContextMenuTarget
        label={`${reference ?? "Inbox entry"} actions`}
        selected={current}
        indicators={!!onSnooze}
        menu={() => (
          <InboxRowMenu
            reference={reference}
            read={read}
            opens={opens}
            disabledReason={disabledReason}
            onOpen={onOpen}
            onMark={onMark}
            onSnooze={onSnooze}
            onDismiss={onDismiss}
          />
        )}
      >
        <div
          className="inbox-entry"
          data-read={read}
          data-static={!opens || undefined}
          data-wrap={wrap || undefined}
          aria-current={current || undefined}
        >
          <span className="inbox-dot">
            <UnreadDot read={read} />
          </span>
          <button
            type="button"
            className="inbox-ticket"
            aria-keyshortcuts={snooze ? "E H" : "E"}
            onClick={(event) => {
              if (opens) onOpen();
              // Opening the detail must leave entry shortcuts on the entry, and
              // one with nothing to open still takes focus for E: WebKit does
              // not focus a clicked button. A pointer click draws no outline;
              // Enter and Space arrive with a detail of 0 and keep it.
              const options: FocusOptions & { focusVisible?: boolean } =
                event.detail > 0 ? { focusVisible: false } : {};
              event.currentTarget.focus(options);
            }}
            onKeyDown={(event) => {
              if (
                event.defaultPrevented ||
                event.metaKey ||
                event.ctrlKey ||
                event.altKey
              )
                return;
              if (
                disabledReason &&
                ["e", "h"].includes(event.key.toLowerCase())
              ) {
                event.preventDefault();
                event.stopPropagation();
                return;
              }
              // Shift+F10 and the ContextMenu key bubble to the row's
              // ContextMenuTarget, which opens the menu under this button.
              if (event.key === "e" || event.key === "E") {
                event.preventDefault();
                event.stopPropagation();
                onMark();
              } else if (snooze && (event.key === "h" || event.key === "H")) {
                event.preventDefault();
                event.stopPropagation();
                setSnoozeRequest((value) => value + 1);
              } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
                // ↑/↓ move between rows, as in every list.
                event.preventDefault();
                const rows = [
                  ...(event.currentTarget
                    .closest(".inbox-body")
                    ?.querySelectorAll<HTMLElement>(".inbox-ticket") ?? []),
                ];
                const index = rows.indexOf(event.currentTarget);
                rows[index + (event.key === "ArrowDown" ? 1 : -1)]?.focus();
              }
            }}
          >
            <span className="inbox-title-line">
              <span className="inbox-icon">{icon}</span>
              {reference && <Reference>{reference}</Reference>}
              <span className="inbox-title">{title}</span>
              {!read && <span className="sr-only">Unread</span>}
              {more > 0 && <span className="sr-only">, {more} more</span>}
            </span>
            <span className="inbox-summary">{summary}</span>
          </button>
          <span className="inbox-trailing">
            <Time value={timestamp} format="compact" focusable={false} />
            <span className="inbox-actions">
              {snooze?.(snoozeRequest)}
              <IconButton
                disabled={!!disabledReason}
                label={
                  disabledReason
                    ? `${markLabel} · ${disabledReason}`
                    : markLabel
                }
                tooltipSide="top"
                aria-keyshortcuts="E"
                onClick={onMark}
              >
                {read ? <Circle /> : <Check />}
              </IconButton>
            </span>
          </span>
          {action}
          {more > 0 && (
            <span className="inbox-more" aria-hidden="true">
              {more} more
            </span>
          )}
        </div>
      </ContextMenuTarget>
    </EntrySlot>
  );
}

/** A conflict or a notice from sync, drawn as any other Inbox row. */
function SyncRow({
  entry,
  mark,
  open,
  disabledReason,
  arriving,
}: {
  entry: SyncEntry;
  arriving: boolean;
  disabledReason?: string | null;
  mark: (read: boolean) => void;
  open: () => void;
}) {
  const Icon =
    entry.icon === "review"
      ? GitCompare
      : entry.icon === "file"
        ? FileExclamationPoint
        : Link2;
  return (
    <InboxRow
      reference={entry.reference}
      title={entry.title}
      summary={entry.summary}
      icon={<Icon aria-hidden="true" />}
      read={entry.read}
      timestamp={entry.timestamp}
      current={false}
      arriving={arriving}
      disabledReason={disabledReason ?? null}
      opens={!!(entry.conflict || entry.reference || entry.target)}
      wrap={entry.file ?? false}
      markLabel={`Mark ${entry.reference ?? (entry.target ? entry.title : "Drive file")} ${entry.conflict ? "review" : "notice"} ${entry.read ? "unread" : "read"}`}
      onOpen={() => {
        if (!entry.read) mark(true);
        open();
      }}
      onMark={() => mark(!entry.read)}
    />
  );
}

const CONFLICT_GROUP = "Changed on two computers";
const slug = (group: string) => group.replaceAll(" ", "-").toLowerCase();

/**
 * The Inbox (DESIGN.md section 9, S08): the list half of a triage split. An
 * entry opens its ticket in the detail pane beside it, so several can be
 * read in a row without leaving the Inbox.
 */
export function Inbox(props: {
  /** Where the selected entry is remembered when you leave the Inbox. */
  places?: PlaceStore;
  active?: boolean;
  revision: number;
  select: (reference: string | null, noteId?: string) => void;
  onBrowse: () => void;
  selected?: string | null;
}) {
  const attention = useInboxAttention();
  const line = useContext(StatusLineContext);
  const content = attention ? (
    <InboxContent {...props} />
  ) : (
    <InboxAttentionProvider revision={props.revision}>
      <InboxContent {...props} />
    </InboxAttentionProvider>
  );
  return line ? content : <StatusLineRegion>{content}</StatusLineRegion>;
}

function InboxContent({
  places,
  active = true,
  revision,
  select,
  onBrowse,
  selected = null,
}: {
  places?: PlaceStore;
  active?: boolean;
  revision: number;
  select: (reference: string | null, noteId?: string) => void;
  /** Opens the ticket list, where tickets can be followed. */
  onBrowse: () => void;
  /** The ticket open beside the Inbox. */
  selected?: string | null;
}) {
  const { entries: sourceEntries } = useSources();
  const attention = useInboxAttention()!;
  const triage = useInboxTriage();
  const [held, setHeld] = useState<Attention | null>(null);
  const [heldSync, setHeldSync] = useState<SyncEntry[] | null>(null);
  const [heldTime, setHeldTime] = useState<number | null>(null);
  const arrivalHold = useHeldArrivals();
  const known = arrivalHold.held;
  const snapshot = held ?? attention;
  const projection = known
    ? {
        ...snapshot,
        entries: snapshot.entries.filter(({ id }) => known.has(`entry:${id}`)),
        waitingChats: snapshot.waitingChats.filter(({ id }) =>
          known.has(`chat:${id}`),
        ),
      }
    : snapshot;
  const chats = useChatClient();
  const chatFeature = useChatRequests();
  const liveNow = useNow();
  const now = heldTime ?? liveNow;
  const [pages, setPages] = useState(1);
  // Attention never disappears behind update paging, even when its event is old.
  const urgent = projection.entries.filter((entry) =>
    needsYou(entry, projection, new Date(now)),
  );
  const updates = projection.entries.filter(
    (entry) => !needsYou(entry, projection, new Date(now)),
  );
  // Folded before paged, so a page is fifty rows and a row holds every update.
  const updateRows = foldRows(updates, new Date(now));
  const shownRows = updateRows.slice(0, pages * PAGE_SIZE);
  const hiddenRows = updateRows.slice(pages * PAGE_SIZE);
  const folded = new Map(updateRows.map((row) => [row[0]!.id, row]));
  const rowEntries = (entry: Entry) => folded.get(entry.id) ?? [entry];
  /** Whether this selection is the row's: any of its updates counts. */
  const inRow = (row: TriageSelection, id: string) =>
    row.kind === "entry"
      ? rowEntries(row.entry).some((one) => id === `entry:${one.id}`)
      : triageId(row) === id;
  const entries = [...urgent, ...shownRows.flatMap((row) => row)];
  // Everything is loaded; only the rows are paged. Headings count them all.
  const hiddenCounts = new Map<string, number>();
  for (const entry of hiddenRows.flat()) {
    const group = attentionGroup(entry, new Date(now));
    hiddenCounts.set(group, (hiddenCounts.get(group) ?? 0) + 1);
  }
  const more = hiddenRows.length > 0;
  const [navigationError, setNavigationError] =
    useState<FailureDescription | null>(null);
  // Pausing the Inbox invalidates walks even if it resumes before they finish.
  const activeVisit = useRef<symbol | null>(null);
  useLayoutEffect(() => {
    if (!active) return;
    activeVisit.current = Symbol();
    return () => {
      activeVisit.current = null;
    };
  }, [active]);
  const sync = useSyncEntries(revision);
  const error = navigationError ?? attention.error ?? sync.failure;
  const loading = attention.loading;
  const waitingInbox = useWaitingDelay(loading && !entries.length && !error);
  const retryInbox = () => {
    setNavigationError(null);
    reload();
    sync.reload();
  };
  const openRun = useContext(RunNavigation);
  const [reviewing, setReviewing] = useState<ConflictSummary | null>(null);
  const [previewFile, setPreviewFile] = useState<string | null>(null);
  const openDocument = useContext(DocumentNavigation);
  const reload = attention.reload;
  const blocked = editingBlockedReason(useWorkspaceState());
  const { pending, perform } = useInboxAction(
    () => {
      reload();
      sync.reload();
    },
    undefined,
    true,
  );
  async function mark(ids: number[], read: boolean, notify = true) {
    if (blocked || !ids.length) return;
    const before = attention.entries.filter((entry) => ids.includes(entry.id));
    const batches: { ids: number[]; requestId: string; undoId?: string }[] = [];
    for (let start = 0; start < ids.length; start += MARK_BATCH)
      batches.push({
        ids: ids.slice(start, start + MARK_BATCH),
        requestId: crypto.randomUUID(),
      });
    const undo = before.map((entry) => ({
      ...entry,
      requestId: crypto.randomUUID(),
    }));
    await perform(
      `Marked updates ${read ? "read" : "unread"}`,
      async () => {
        for (const batch of batches)
          await inboxClient.setRead(batch.ids, read, batch.requestId);
      },
      notify
        ? async () => {
            for (const entry of undo)
              await inboxClient.setRead(
                [entry.id],
                entry.read,
                entry.requestId,
              );
          }
        : undefined,
    );
  }
  async function snooze(entry: Entry, choice: SnoozeChoice) {
    if (blocked) return;
    const due = snoozeInstant(choice, new Date());
    const requestId = crypto.randomUUID();
    const undoId = crypto.randomUUID();
    let before: string | null | undefined;
    await perform(
      `Reminder set for ${entry.reference}`,
      async () => {
        if (before === undefined)
          before = await inboxClient.reminder(entry.reference);
        await inboxClient.snooze(entry.reference, due, requestId);
      },
      () => inboxClient.snooze(entry.reference, before ?? null, undoId),
    );
  }
  async function markSync(ids: string[], read: boolean) {
    if (blocked || !ids.length) return;
    const before = sync.entries.filter((entry) => ids.includes(entry.id));
    await perform(
      `Marked updates ${read ? "read" : "unread"}`,
      () => syncReview.setRead(ids, read),
      async () => {
        for (const entry of before)
          await syncReview.setRead([entry.id], entry.read);
      },
      read ? "mark updates as read" : "mark as unread",
    );
  }
  async function refreshReviewedConflict({ kind, id }: ConflictSummary) {
    try {
      const remaining = (await syncReview.conflicts()).find(
        (conflict) => conflict.kind === kind && conflict.id === id,
      );
      const current = remaining ? fromConflict(remaining) : null;
      setHeldSync(
        (held) =>
          held?.flatMap((entry) => {
            if (entry.conflict?.kind !== kind || entry.conflict.id !== id) {
              return [entry];
            }
            return current ? [{ ...current, timestamp: entry.timestamp }] : [];
          }) ?? null,
      );
    } catch {
      // A failed refresh cannot confirm that the held row is resolved.
    }
    sync.reload();
  }
  const syncShown = (heldSync ?? sync.entries).filter(
    ({ id }) => !known || known.has(`sync:${id}`),
  );
  // What is waiting behind "N new": live, and not in the list as shown.
  const listed = new Set([
    ...projection.entries.map(({ id }) => `entry:${id}`),
    ...projection.waitingChats.map(({ id }) => `chat:${id}`),
    ...syncShown.map(({ id }) => `sync:${id}`),
  ]);
  const newEntries = attention.entries.filter(
    ({ id }) => !listed.has(`entry:${id}`),
  );
  const newChats = attention.waitingChats.filter(
    ({ id }) => !listed.has(`chat:${id}`),
  );
  const newCount =
    held || known
      ? newEntries.length +
        newChats.length +
        sync.entries.filter(({ id }) => !listed.has(`sync:${id}`)).length
      : 0;
  const newNeedsYou =
    newChats.length +
    newEntries.filter((entry) => needsYou(entry, attention, new Date(liveNow)))
      .length;
  // Holding waits for both reads: an unread list would hold nothing at all.
  arrivalHold.settle(
    {
      entries: projection.entries,
      waiting: projection.waitingChats,
      sync: syncShown,
    },
    !loading && !sync.loading,
  );
  /** Freezes the list; `known` keeps what waits behind "N new" out of it. */
  function hold(fresh: Attention, only: ReadonlySet<string> | null) {
    setHeld(
      only
        ? {
            ...fresh,
            entries: fresh.entries.filter(({ id }) => only.has(`entry:${id}`)),
            waitingChats: fresh.waitingChats.filter(({ id }) =>
              only.has(`chat:${id}`),
            ),
          }
        : fresh,
    );
    setHeldSync(
      only
        ? sync.entries.filter(({ id }) => only.has(`sync:${id}`))
        : sync.entries,
    );
    setHeldTime(liveNow);
  }
  function showNew() {
    arrivalHold.release();
    if (held) {
      setHeld(attention);
      setHeldSync(sync.entries);
      setHeldTime(liveNow);
    }
    focusFirst.current = true;
  }
  const unreadShown = entries.filter(
    (e) =>
      !(attention.entries.find((entry) => entry.id === e.id)?.read ?? e.read),
  );
  const unreadSync = syncShown
    .filter(
      (e) =>
        !(sync.entries.find((current) => current.id === e.id)?.read ?? e.read),
    )
    .map((e) => e.id);
  // A conflict still waiting for review needs you as much as an approval does.
  const unreadConflicts = syncShown.some(
    (e) => e.conflict && unreadSync.includes(e.id),
  );
  // A held row shows what the Chat is now, not what it was when held: the
  // live waiting list, then the live active list (a Chat that resumed has left
  // the first), and the held value only for one in neither (an archived Chat).
  const currentChat = (chat: ChatSummary) =>
    attention.waitingChats.find((current) => current.id === chat.id) ??
    attention.chats.find((current) => current.id === chat.id) ??
    chat;
  const chatUnseen = (chat: ChatSummary) => currentChat(chat).status.unseen;
  const unreadWaiting = projection.waitingChats.filter(chatUnseen);
  const unreadCount =
    unreadShown.length + unreadSync.length + unreadWaiting.length;
  // Many records from one sync share a group, so they do not bury the rest.
  const conflicts = syncShown.filter((entry) => entry.conflict);
  const together = conflicts.length > GROUPED_CONFLICTS;
  const [allConflicts, setAllConflicts] = useState(false);
  const grouped = new Map<string, (Entry | SyncEntry)[]>([
    ["Needs you", []],
    [CONFLICT_GROUP, []],
    ["Updates", []],
    ["Earlier", []],
  ]);
  for (const entry of [
    ...urgent,
    ...shownRows.map((row) => row[0]!),
    ...syncShown,
  ].sort((a, b) => b.timestamp.localeCompare(a.timestamp))) {
    const group =
      together && "summary" in entry && entry.conflict
        ? CONFLICT_GROUP
        : "summary" in entry
          ? entry.conflict
            ? "Needs you"
            : attentionGroup(entry, new Date(now))
          : needsYou(entry, projection, new Date(now))
            ? "Needs you"
            : attentionGroup(entry, new Date(now));
    grouped.get(group)?.push(entry);
  }
  grouped.get("Needs you")?.sort((a, b) => {
    const priority = (entry: Entry | SyncEntry) =>
      "kind" in entry && entry.kind === "status" ? 1 : 0;
    return (
      priority(a) - priority(b) ||
      (priority(a) === 0 ? a.timestamp.localeCompare(b.timestamp) : 0)
    );
  });
  const isRead = (entry: Entry) =>
    attention.entries.find(({ id }) => id === entry.id)?.read ?? entry.read;
  const groups = [...grouped].filter(
    ([group, items]) =>
      items.length || (group === "Needs you" && projection.waitingChats.length),
  );
  const arrivals = useNewEntries(
    [
      ...projection.waitingChats.map((chat) => `chat:${chat.id}`),
      ...groups.flatMap(([, items]) => items.map((item) => String(item.id))),
    ],
    !loading,
    pages,
  );
  /** Toggles: the Chat becomes the opposite of what its row shows now. */
  async function markChat(chat: ChatSummary) {
    if (blocked) return;
    const before = !chatUnseen(chat);
    const read = !before;
    const id = chat.id;
    const set = async (value: boolean) => {
      if (value) await chats.markRead(id);
      else await chats.markUnread(id);
    };
    await perform(
      `Marked Chat ${read ? "read" : "unread"}`,
      () => set(read),
      () => set(before),
    );
  }
  function markAll() {
    if (blocked) return;
    const numeric = unreadShown.map((entry) => entry.id);
    const batches: { ids: number[]; requestId: string; undoId?: string }[] = [];
    for (let start = 0; start < numeric.length; start += MARK_BATCH)
      batches.push({
        ids: numeric.slice(start, start + MARK_BATCH),
        requestId: crypto.randomUUID(),
        undoId: crypto.randomUUID(),
      });
    void perform(
      "Marked shown entries read",
      async () => {
        for (const batch of batches)
          await inboxClient.setRead(batch.ids, true, batch.requestId);
        if (unreadSync.length) await syncReview.setRead(unreadSync, true);
        for (const chat of unreadWaiting) await chats.markRead(chat.id);
      },
      async () => {
        for (const batch of batches)
          await inboxClient.setRead(batch.ids, false, batch.undoId);
        if (unreadSync.length) await syncReview.setRead(unreadSync, false);
        for (const chat of unreadWaiting) await chats.markUnread(chat.id);
      },
    );
  }
  const queue: TriageSelection[] = [
    ...projection.waitingChats.map((chat) => ({
      kind: "chat" as const,
      chat,
    })),
    ...groups.flatMap(([, items]) =>
      items.flatMap((entry) =>
        "summary" in entry ? [] : [{ kind: "entry" as const, entry }],
      ),
    ),
  ];
  const selectionVersion = useRef(0);
  function guardSelection() {
    const visit = activeVisit.current;
    const version = selectionVersion.current;
    const getTriageVersion = triage?.getSelectionVersion;
    const triageVersion = getTriageVersion?.();
    return () =>
      activeVisit.current === visit &&
      selectionVersion.current === version &&
      getTriageVersion?.() === triageVersion;
  }
  /**
   * Without `latest` this is a pressed row, and the list stays as shown.
   * With it, the person asked for the list as it is now.
   */
  function openSelection(
    selection: TriageSelection,
    latest?: Attention,
    markOpened = true,
  ) {
    const fresh = latest ?? attention;
    selectionVersion.current += 1;
    if (triage) hold(fresh, latest ? null : known);
    triage?.choose(selection);
    setNavigationError(null);
    if (selection.kind === "chat") {
      // The Chat opens beside the list at its decision; no ticket or card.
      select(null);
    } else {
      const entry = selection.entry;
      const unread = rowEntries(entry)
        .filter(
          (one) =>
            !(fresh.entries.find(({ id }) => id === one.id)?.read ?? one.read),
        )
        .map((one) => one.id);
      if (markOpened && unread.length) void mark(unread, true, false);
      if (entry.kind === "activity") select(entry.reference, entry.from_value);
      else if (entry.kind === "automation_run" && openRun)
        openRun(entry.from_value);
      else select(entry.reference);
    }
  }
  const hiddenQueue: TriageSelection[] = hiddenRows.map((row) => ({
    kind: "entry",
    entry: row[0]!,
  }));
  const allQueue = [...queue, ...hiddenQueue];
  // Recall the successor even if the previous entry was removed while away.
  const restored = useRef(false);
  const focusSelection = useRef(false);
  useEffect(() => {
    if (!active || restored.current || loading) return;
    restored.current = true;
    const place = places?.recall("inbox", "inbox");
    if (!place?.selected) return;
    const isCurrentVisit = guardSelection();
    async function restore(left: string, neighbors: string[]) {
      const fresh =
        (await attention.readLatest?.(isCurrentVisit).catch(() => attention)) ??
        attention;
      if (!isCurrentVisit()) return;
      const indexed = new Map<string, TriageSelection>([
        ...fresh.waitingChats.map(
          (chat) => [`chat:${chat.id}`, { kind: "chat", chat }] as const,
        ),
        ...fresh.entries.map(
          (entry) => [`entry:${entry.id}`, { kind: "entry", entry }] as const,
        ),
      ]);
      const next = [left, ...neighbors].find((id) => indexed.has(id));
      const entry = next ? indexed.get(next) : undefined;
      if (!entry) {
        places?.forget("inbox", "inbox");
        select(null);
        return;
      }
      const paged = foldRows(
        fresh.entries.filter(
          (item) => !needsYou(item, fresh, new Date(liveNow)),
        ),
        new Date(liveNow),
      ).findIndex((row) => row.some((item) => `entry:${item.id}` === next));
      if (paged >= pages * PAGE_SIZE)
        setPages(Math.floor(paged / PAGE_SIZE) + 1);
      focusSelection.current = true;
      arrivalHold.release();
      openSelection(entry, fresh, false);
    }
    void restore(place.selected, place.neighbors ?? []);
  });
  const selectedId = triage?.selection ? triageId(triage.selection) : null;
  useEffect(() => {
    if (!active || !restored.current || !selectedId) return;
    const ordered = allQueue.map(triageId);
    const index = allQueue.findIndex((row) => inRow(row, selectedId));
    if (index < 0) return;
    places?.remember("inbox", "inbox", {
      selected: selectedId,
      neighbors: [
        ...ordered.slice(index + 1),
        ...ordered.slice(0, index).reverse(),
      ],
    });
  });
  async function walk(direction: 1 | -1, focusRow = false) {
    if (activeVisit.current === null) return;
    selectionVersion.current += 1;
    const isCurrentVisit = guardSelection();
    const selected = triage?.selection;
    const index = selected
      ? queue.findIndex((row) => inRow(row, triageId(selected)))
      : -1;
    const next = queue[index < 0 ? 0 : index + direction];
    try {
      const fresh = (await attention.readLatest?.(isCurrentVisit)) ?? attention;
      if (!isCurrentVisit()) return;
      // Stepping on is the person asking for the list as it is now.
      arrivalHold.release();
      if (next) {
        focusSelection.current = focusRow && next.kind === "entry";
        openSelection(next, fresh);
      } else hold(fresh, null);
    } catch (reason) {
      if (!isCurrentVisit()) return;
      setNavigationError(describeFailure(reason, "load the next Inbox entry"));
    }
  }
  useEffect(() => {
    if (!triage || !active) return;
    return onInboxAction((action) => {
      if (action === "next") void walk(1);
      else if (action === "previous") void walk(-1);
    });
  });
  useLayoutEffect(() => {
    if (!active) return;
    triage?.registerWalk(walk);
    const selected = triage?.selection;
    const index = selected
      ? queue.findIndex((row) => inRow(row, triageId(selected)))
      : -1;
    triage?.setPosition(
      // Rows not paged in yet still count, as they do in the group headings.
      index < 0
        ? null
        : { index: index + 1, total: queue.length + hiddenRows.length },
    );
  });
  useEffect(() => {
    if (!triage || !active) return;
    const key = (event: KeyboardEvent) => {
      const target = event.target;
      if (
        event.defaultPrevented ||
        event.isComposing ||
        event.repeat ||
        !(target instanceof HTMLElement) ||
        target.closest(
          'input,textarea,select,[contenteditable="true"],[role="textbox"],[role="dialog"],[role="menu"],[role="listbox"]',
        )
      )
        return;
      if (
        !matchesShortcut(event, "inbox-next") &&
        !matchesShortcut(event, "inbox-previous")
      )
        return;
      if (!target.closest(".ticket-workspace,.inbox")) return;
      event.preventDefault();
      event.stopPropagation();
      void walk(
        matchesShortcut(event, "inbox-next") ? 1 : -1,
        target.matches(".inbox-ticket"),
      );
    };
    const focus = (event: FocusEvent) => {
      const target = event.target;
      if (
        target instanceof HTMLElement &&
        !target.closest(
          '.ticket-workspace,.inbox,[role="menu"],[role="dialog"],[data-slot="status-line"]',
        )
      ) {
        setHeld(null);
        setHeldSync(null);
        setHeldTime(null);
      }
    };
    window.addEventListener("keydown", key, true);
    document.addEventListener("focusin", focus);
    return () => {
      window.removeEventListener("keydown", key, true);
      document.removeEventListener("focusin", focus);
    };
  });
  // "Show 50 more": the first new row takes focus when the button had it.
  const arriving = useRef<ReadonlySet<Element> | null>(null);
  const revealingRead = useRef(false);
  const body = useRef<HTMLDivElement>(null);
  // The button leaves with its rows, so focus goes to the top of the list.
  const focusFirst = useRef(false);
  useEffect(() => {
    if (!focusFirst.current) return;
    focusFirst.current = false;
    if (body.current) body.current.scrollTop = 0;
    body.current?.querySelector<HTMLElement>(".inbox-ticket")?.focus();
  });
  useStickyGroupHeadings(body);
  useLayoutEffect(() => {
    if (!focusSelection.current || !selectedId) return;
    focusSelection.current = false;
    body.current
      ?.querySelector<HTMLElement>('[aria-current="true"] .inbox-ticket')
      ?.focus();
  }, [selectedId]);
  useEffect(() => {
    if (revealingRead.current) {
      body.current
        ?.querySelector<HTMLElement>('[data-read="true"] .inbox-ticket')
        ?.focus();
      revealingRead.current = false;
    }
    const before = arriving.current;
    if (!before) return;
    const first = [
      ...(body.current?.querySelectorAll<HTMLElement>(".inbox-ticket") ?? []),
    ].find((row) => !before.has(row));
    if (!first) return;
    arriving.current = null;
    first.focus();
  }, [shownRows.length]);
  return (
    <div
      className="inbox"
      onPointerEnter={() => arrivalHold.enter("pointer")}
      onPointerLeave={() => arrivalHold.leave("pointer")}
      onFocus={(event) => {
        if (body.current?.contains(event.target)) arrivalHold.enter("focus");
      }}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget))
          arrivalHold.leave("focus");
      }}
    >
      <PaneHeader
        title="Inbox"
        leadingActions={
          newCount > 0 && (
            <Button
              variant="secondary"
              size="compact"
              data-inbox-new=""
              aria-label={`Show ${plural(newCount, "new item")}.${
                newNeedsYou === 0
                  ? ""
                  : newNeedsYou === 1
                    ? " One needs you."
                    : ` ${newNeedsYou} need you.`
              }`}
              onClick={showNew}
            >
              {newNeedsYou > 0 && <StatusDot tone="attention" size={6} />}
              {newCount} new
            </Button>
          )
        }
        actions={
          // Only while something shown is unread (list I-07).
          unreadCount > 0 && (
            <Tooltip content={blocked ?? "Mark all shown unread entries read"}>
              <span>
                <Button
                  variant="ghost"
                  size="sm"
                  disabled={!!blocked || pending}
                  onClick={markAll}
                >
                  <DesktopIcon name="CheckCheck" size={14} />
                  Mark all read
                </Button>
              </span>
            </Tooltip>
          )
        }
      />
      <div
        className="inbox-body"
        ref={body}
        onFocusCapture={(event) => {
          if (
            triage &&
            !held &&
            event.target instanceof HTMLElement &&
            event.target.closest(".inbox-entry")
          )
            hold(attention, known);
        }}
      >
        {loading && !entries.length && !error && (
          <WaitingGate when={waitingInbox}>
            <LoadingRows kind="inbox" label="Loading Inbox" />
          </WaitingGate>
        )}
        {error &&
          (groups.length ||
          projection.waitingChats.length ||
          navigationError ? (
            <FailureAlert size="compact" failure={error} onRetry={retryInbox} />
          ) : (
            <FailureState
              failure={
                error === attention.error
                  ? { ...error, title: "Couldn’t load the Inbox" }
                  : error
              }
              onRetry={retryInbox}
            />
          ))}
        {!loading &&
          !sync.loading &&
          !error &&
          projection.needsCount === 0 &&
          !unreadConflicts &&
          (groups.length ? (
            <EmptyState
              icon={<CheckCheck />}
              title={emptyCopy("inbox-caught-up").title}
              description={emptyCopy("inbox-caught-up").sentence}
              action={
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={() => {
                    const allPages = Math.max(
                      1,
                      Math.ceil(updateRows.length / PAGE_SIZE),
                    );
                    if (pages < allPages) {
                      revealingRead.current = true;
                      setPages(allPages);
                    } else {
                      body.current
                        ?.querySelector<HTMLElement>(
                          '[data-read="true"] .inbox-ticket',
                        )
                        ?.focus();
                    }
                  }}
                >
                  {emptyCopy("inbox-caught-up").action}
                </Button>
              }
            />
          ) : (
            <EmptyState
              icon={<CheckCheck />}
              title={emptyCopy("inbox-caught-up").title}
              description={emptyCopy("inbox-caught-up").sentence}
              action={
                <Button variant="secondary" size="sm" onClick={onBrowse}>
                  Browse all tickets
                </Button>
              }
            />
          ))}
        {groups.map(([group, items]) => (
          <section
            key={group}
            className={group === CONFLICT_GROUP ? "inbox-conflicts" : undefined}
            aria-labelledby={`inbox-group-${slug(group)}`}
          >
            <h2 id={`inbox-group-${slug(group)}`} data-sticky-group-heading>
              {(group === "Needs you" || group === CONFLICT_GROUP) && (
                <StatusDot tone="attention" size={6} />
              )}
              {group}
              <Count>
                {items.reduce(
                  (total, item) =>
                    total + ("summary" in item ? 1 : rowEntries(item).length),
                  0,
                ) +
                  (hiddenCounts.get(group) ?? 0) +
                  (group === "Needs you" ? projection.waitingChats.length : 0)}
              </Count>
              {group === CONFLICT_GROUP && (
                <Button
                  variant="ghost"
                  size="compact"
                  onClick={() => setReviewing(conflicts[0]!.conflict!)}
                >
                  Review all…
                </Button>
              )}
            </h2>
            <ul className="inbox-entries">
              {group === "Needs you" &&
                projection.waitingChats.map((heldChat) => {
                  const chat = currentChat(heldChat);
                  const turn = chat.status.attention_turn;
                  const open = () =>
                    triage
                      ? openSelection({ kind: "chat", chat })
                      : chatFeature.requestChat({
                          kind: "open",
                          chatId: chat.id,
                          retention: chat.retention,
                        });
                  const resume = !!(
                    turn &&
                    chat.status.can_continue &&
                    chats.continueInterrupted
                  );
                  return (
                    <InboxRow
                      key={`chat:${chat.id}`}
                      arriving={arrivals.has(`chat:${chat.id}`)}
                      reference={null}
                      title={
                        <>
                          {chat.title}
                          <span className="sr-only">
                            , {chat.harness_name},
                          </span>
                        </>
                      }
                      summary={
                        <ChatStatus
                          status={chat.status}
                          activity={chat.activity}
                        />
                      }
                      icon={
                        <HarnessMark
                          harness={chat.harness_id ?? ""}
                          name={chat.harness_name}
                          decorative
                        />
                      }
                      read={!chatUnseen(chat)}
                      timestamp={chat.updated_at}
                      current={
                        triage?.selection?.kind === "chat" &&
                        triage.selection.chat.id === chat.id
                      }
                      markLabel={`Mark ${chat.title} ${chatUnseen(chat) ? "read" : "unread"}`}
                      disabledReason={blocked}
                      onMark={() => void markChat(chat)}
                      onOpen={open}
                      action={
                        turn && (
                          <Button
                            data-inbox-primary
                            variant="outline"
                            size="sm"
                            disabled={resume && (pending || !!blocked)}
                            onClick={() =>
                              resume
                                ? void perform("Chat continued", () =>
                                    chats.continueInterrupted!(chat.id, turn),
                                  )
                                : open()
                            }
                          >
                            {resume ? "Continue" : "Fix"}
                          </Button>
                        )
                      }
                      {...(turn &&
                        chats.dismissTurnAttention && {
                          onDismiss: () =>
                            void perform("Dismissed", async () => {
                              await chats.dismissTurnAttention!(chat.id, turn);
                              setHeld(
                                (value) =>
                                  value && {
                                    ...value,
                                    waitingChats: value.waitingChats.filter(
                                      ({ id }) => id !== chat.id,
                                    ),
                                  },
                              );
                            }),
                        })}
                    />
                  );
                })}
              {(group === CONFLICT_GROUP && !allConflicts
                ? items.slice(0, GROUPED_CONFLICTS)
                : items
              ).map((e) => {
                if ("summary" in e)
                  return (
                    <SyncRow
                      key={e.id}
                      arriving={arrivals.has(String(e.id))}
                      entry={{
                        ...e,
                        ...(group === CONFLICT_GROUP && {
                          summary: `${e.fields} · also changed on another computer`,
                        }),
                        read:
                          sync.entries.find((entry) => entry.id === e.id)
                            ?.read ?? e.read,
                      }}
                      disabledReason={blocked}
                      mark={(read) => void markSync([e.id], read)}
                      open={() => {
                        if (e.conflict) setReviewing(e.conflict);
                        else if (e.target?.kind === "document")
                          openDocument?.(e.target.id, "Back to Inbox");
                        else if (e.target?.kind === "attachment_tags")
                          setPreviewFile(e.target.id);
                        else if (e.reference) {
                          // This Ticket replaces the entry read before it:
                          // that entry's triage card and Chat do not stay.
                          selectionVersion.current += 1;
                          triage?.choose(null);
                          select(e.reference);
                        }
                      }}
                    />
                  );
                const noun = entryNoun(e);
                const row = rowEntries(e);
                const currentRead = row.every(isRead);
                const reviewStatus =
                  e.kind === "status" && e.to_value === "In review"
                    ? attention.statuses.get(e.reference)
                    : undefined;
                // What the reviewed ticket shows now, in its Project's words.
                const reviewOwn = reviewStatus
                  ? attention.projectStatuses?.get(e.reference)
                  : undefined;
                return (
                  <InboxRow
                    key={e.id}
                    arriving={arrivals.has(String(e.id))}
                    reference={e.reference || null}
                    title={e.title}
                    summary={
                      reviewStatus && reviewStatus !== "In review" ? (
                        <>Review resolved · {reviewOwn?.name ?? reviewStatus}</>
                      ) : needsYou(e, projection, new Date(now)) &&
                        e.kind === "status" ? (
                        <>
                          <span className="inbox-agent-name">
                            {e.editing_agent}
                          </span>{" "}
                          moved it to {e.to_project_status?.name ?? "In review"}
                          , waiting for you
                        </>
                      ) : e.kind === "activity" &&
                        !e.deleted &&
                        e.editing_agent ? (
                        <>
                          <span className="inbox-agent-name">
                            {e.editing_agent}
                          </span>
                          : {progressBrief(e.to_value)}
                        </>
                      ) : (
                        summarize(e, sourceEntries)
                      )
                    }
                    icon={
                      <EntryIcon
                        entry={
                          reviewStatus
                            ? {
                                ...e,
                                to_value: reviewStatus,
                                to_project_status: reviewOwn,
                              }
                            : e
                        }
                      />
                    }
                    read={currentRead}
                    more={row.length - 1}
                    timestamp={e.timestamp}
                    current={
                      triage
                        ? row.some((one) => selectedId === `entry:${one.id}`)
                        : selected === e.reference
                    }
                    markLabel={`Mark ${e.reference || e.title} ${noun} ${currentRead ? "unread" : "read"}`}
                    onOpen={() => openSelection({ kind: "entry", entry: e })}
                    action={
                      e.run_needs_you &&
                      openRun && (
                        <Button
                          variant="outline"
                          size="sm"
                          data-inbox-primary
                          onClick={() =>
                            openSelection({ kind: "entry", entry: e })
                          }
                        >
                          Fix
                        </Button>
                      )
                    }
                    {...(e.run_needs_you && {
                      onDismiss: () =>
                        void perform("Dismissed", async () => {
                          await automationsClient.dismissRun(e.from_value);
                          setHeld(
                            (value) =>
                              value && {
                                ...value,
                                entries: value.entries.map((one) =>
                                  one.id === e.id
                                    ? {
                                        ...one,
                                        read: true,
                                        run_needs_you: false,
                                      }
                                    : one,
                                ),
                              },
                          );
                        }),
                    })}
                    disabledReason={blocked}
                    onMark={() =>
                      void mark(
                        row.map(({ id }) => id),
                        !currentRead,
                      )
                    }
                    {...(e.kind === "reminder" && {
                      onSnooze: (choice: SnoozeChoice) =>
                        void snooze(e, choice),
                      snooze: (request: number) => (
                        <Snooze
                          entry={e}
                          openRequest={request}
                          disabled={!!blocked || pending}
                          snooze={(choice) => snooze(e, choice)}
                        />
                      ),
                    })}
                  />
                );
              })}
            </ul>
            {group === CONFLICT_GROUP &&
              !allConflicts &&
              items.length > GROUPED_CONFLICTS && (
                <Button
                  variant="ghost"
                  size="compact"
                  onClick={() => setAllConflicts(true)}
                >
                  {`Show ${items.length - GROUPED_CONFLICTS} more`}
                </Button>
              )}
          </section>
        ))}
        {more && (
          <Pager
            more={Math.min(PAGE_SIZE, hiddenRows.length)}
            noun="Inbox entries"
            loading={loading}
            onMore={() => {
              arriving.current = document.activeElement?.closest(
                '[data-slot="pager"]',
              )
                ? new Set(body.current?.querySelectorAll(".inbox-ticket"))
                : null;
              setPages(pages + 1);
            }}
          />
        )}
        {previewFile && (
          <AttachmentPreview
            target={{ id: previewFile }}
            showDetailsOnOpen
            onClose={() => setPreviewFile(null)}
          />
        )}
        {reviewing && (
          <ConflictReview
            conflict={reviewing}
            onClose={() => setReviewing(null)}
            onResolved={refreshReviewedConflict}
          />
        )}
      </div>
    </div>
  );
}
export function Follow({
  reference,
  revision,
  chip = false,
}: {
  reference: string;
  revision: number;
  /** A chip that reads "Following" when on, for the narrow pane’s chip bar. */
  chip?: boolean;
}) {
  const [following, setFollowing] = useState(false);
  const [error, setError] = useState<FailureDescription | null>(null);
  useEffect(() => {
    let active = true;
    void inboxClient
      .isFollowing(reference)
      .then((value) => {
        if (active) {
          setFollowing(value);
          setError(null);
        }
      })
      .catch((e: unknown) => {
        if (active) setError(describeFailure(e, "check Follow"));
      });
    return () => {
      active = false;
    };
  }, [reference, revision]);
  async function toggle() {
    try {
      await inboxClient.setFollowing(reference, !following);
      setFollowing(!following);
      setError(null);
    } catch (e) {
      setError(
        describeFailure(
          e,
          following ? `unfollow ${reference}` : `follow ${reference}`,
        ),
      );
    }
  }
  if (chip)
    return (
      <>
        <Button
          variant="outline"
          size="sm"
          role="switch"
          aria-checked={following}
          onClick={() => void toggle()}
        >
          <Eye data-icon="inline-start" aria-hidden="true" />
          {following ? "Following" : "Follow"}
        </Button>
        {error && <FailureState size="inline" failure={error} />}
      </>
    );
  return (
    <>
      <label className="rail-follow">
        <Switch checked={following} onCheckedChange={() => void toggle()} />
        Follow
      </label>
      {error && <FailureState size="inline" failure={error} />}
    </>
  );
}
