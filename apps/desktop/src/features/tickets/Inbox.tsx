import { RecordAgentFace } from "@/features/agents/RecordAgentFace";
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
  selectedReviewNumber,
  triageId,
  type TriageSelection,
} from "./inbox-triage-context";
import type { Attention } from "./use-inbox-attention";
import { matchesShortcut, shortcutLabel } from "@/lib/shortcuts";
import { emptyCopy } from "@/lib/empty-copy-views";
import { GROUPED_CONFLICTS } from "@/features/sync/sync-status";
import {
  memo,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useSteady } from "@/lib/steady";
import {
  ArrowUpRight,
  Check,
  CheckCheck,
  Circle,
  Clock,
  Eye,
  FileExclamationPoint,
  Layers,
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
import { Pager } from "@/components/ui/pager";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { EmptyState } from "@/components/ui/empty-state";
import { IconButton } from "@/components/ui/icon-button";
import { PaneHeader } from "@/components/ui/list-header";
import { StatusDot } from "@/components/ui/status-dot";
import { Tooltip } from "@/components/ui/tooltip";
import { automationsClient } from "@/features/automations/client";
import { RunNavigation } from "@/features/automations/navigation";
import {
  DocumentNavigation,
  PlanNavigation,
} from "@/features/documents/navigation";
import { AttachmentPreview } from "@/features/attachments/AttachmentPreview";
import { Time } from "@/components/ui/time";
import { formatTime, plural, startOfLocalDay } from "@/lib/format";
import { useNowSelector } from "@/lib/use-now";
import { inboxClient } from "@/lib/api/inbox";
import { plansClient } from "@/lib/api/plans";
import { browserClient } from "@/lib/api/browser";
import { DraftRecoveryReadyContext } from "@/lib/draft-recovery-context";
import { todayClient } from "@/lib/api/today";
import { TodayMenuItem } from "@/features/today/TodayMenuItem";
import { TodayTicketCopy } from "@/features/today/TodayTicketCopy";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { StatusIcon } from "./StatusIcon";
import { progressBrief } from "./progress-brief";
import {
  entryNoun,
  attentionGroup,
  needsYou,
  countInboxNeeds,
  projectInboxAttention,
  askingChat,
  delegatedAnswer,
  olderReview,
  snoozeChoices,
  snoozeInstant,
  summarize,
  reviewClosingSource,
  reviewCompletionReason,
  ticketUnavailable,
  type Entry,
  type SnoozeChoice,
} from "./inboxModel";
import "./inbox.css";
import { EntrySlot, UnreadDot } from "./inbox-motion";
import { useHeldArrivals, useNewEntries } from "./inbox-arrivals";
import { Reference } from "@/components/ui/reference";
import { lazyView } from "@/app/lazy-view";
import { ChatStatus } from "@/features/chats/ChatStatus";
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

import { reviewOutcomes, usesReviewOutcomes } from "./ticket-outcomes";
import { InboxAttentionProvider } from "./inbox-attention";
import { useInboxAttention } from "./use-inbox-attention";
import { useChatClient, type ChatSummary } from "@/features/chats/client";
import { useChatRequests } from "@/features/chats/chat-contexts";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { WaitingQuestionRow } from "./WaitingQuestionRow";
import { useEditingHarness } from "@/features/chats/editing-harness";
import { client, type Ticket } from "@/lib/api/client";
import { statusWord } from "@/lib/statuses";
import {
  completeReviewOutcome,
  outdatedCheck,
  reviewMoveLabel,
  restoreReviewOutcome,
} from "./use-ticket-review-decision";
import { CHANGED_AFTER_CHECK } from "./check-words";
import { useTicket, useTicketChanged } from "./open-ticket";
import { useRequestedTicket } from "./ticket-agent-context";
import { InboxReviewPreview } from "./InboxReviewPreview";
import { waitingPlanReportsRead } from "@/features/plans/review/reads";
import { WaitingReportRow } from "@/features/plans/review/WaitingReportRow";
import { useRead, useWrote } from "@/lib/workspace-reads";
import { Snooze } from "./Snooze";
import { Count } from "@/components/ui/count";

export { Snooze } from "./Snooze";

const ConflictReview = lazyView(() =>
  import("@/features/sync-review/ConflictReview").then(
    (module) => module.ConflictReview,
  ),
);
const PAGE_SIZE = 50;
const MARK_BATCH = 100;
const OLDER_REVIEWS = "Reviews older than seven days";

function mergeWaitingChats(
  entries: (Entry | SyncEntry)[],
  chats: ChatSummary[],
  now: number,
  targets: Parameters<typeof delegatedAnswer>[2],
): (Entry | SyncEntry | { chat: ChatSummary })[] {
  const ordered = [
    ...entries.map((entry) => ({
      entry,
      priority:
        "summary" in entry
          ? 0
          : entry.kind === "reminder"
            ? 2
            : entry.kind === "status"
              ? 1
              : 0,
      time: Date.parse(entry.timestamp),
    })),
    ...chats.map((chat) => {
      const answer = delegatedAnswer(chat, now, targets);
      return {
        entry: { chat },
        priority: answer ? 1 : 0,
        time: Date.parse(answer?.ended_at ?? chat.updated_at),
      };
    }),
  ];
  return ordered
    .sort(
      (left, right) =>
        left.priority - right.priority ||
        (left.priority === 0 ? left.time - right.time : right.time - left.time),
    )
    .map(({ entry }) => entry);
}

function reviewsByPlan(entries: readonly Entry[]) {
  const groups = new Map<string, Entry[]>();
  for (const entry of entries) {
    const id = entry.review_cycle?.plan_id;
    if (!id) continue;
    const members = groups.get(id);
    if (members) members.push(entry);
    else groups.set(id, [entry]);
  }
  return groups;
}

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
  if (entry.agent_id) return <RecordAgentFace id={entry.agent_id} />;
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

type InboxRowActions = {
  ticketActions?: boolean | undefined;
  reviewActions?:
    | {
        number: number;
        pending: boolean;
        openSource: (url: string) => void;
        complete: (
          changed: (ticket: Ticket) => Promise<void>,
          shown?: Ticket,
        ) => void;
        askForChange: () => void;
      }
    | undefined;
  onDismissReminder?: (() => void) | undefined;
};

function InboxReviewMenu({
  reference,
  actions,
  reason,
}: {
  reference: string;
  actions: NonNullable<InboxRowActions["reviewActions"]>;
  reason: string | undefined;
}) {
  const { Item } = useMenuParts();
  const { value: ticket, failure, retry } = useTicket(reference);
  const recoveryReady = useContext(DraftRecoveryReadyContext);
  const requestedTicket = useRequestedTicket();
  const changed = useTicketChanged();
  const source = failure ? null : reviewClosingSource(ticket);
  const blocked =
    reason ?? (failure ? `${failure.title}. ${failure.sentence}` : null);
  const unavailable = blocked ?? ticketUnavailable(ticket);
  const active =
    ticket?.status === "In review" &&
    ticket.status_history_number === actions.number &&
    !ticket.trashed;
  const configured = ticket && usesReviewOutcomes(ticket);
  const outcomes = ticket && reviewOutcomes(ticket);
  const accept = ticket ? reviewMoveLabel(ticket) : "Move to Done";
  const sendBack = configured
    ? (outcomes?.back?.name ?? "Ask for a change")
    : "Ask for a change";
  const completeReason =
    blocked ?? reviewCompletionReason(ticket, actions.number);
  const askReason =
    unavailable ?? (!recoveryReady ? "Drafts are still being restored." : null);
  return (
    <>
      {source && active && (
        <Item onSelect={() => actions.openSource(source.url)}>
          <ArrowUpRight aria-hidden="true" />
          Open on {source.provider_name}
        </Item>
      )}
      {accept && (!source || !active) && (
        <Item
          disabled={actions.pending || !!completeReason}
          reason={completeReason}
          onSelect={() => actions.complete(changed, ticket ?? undefined)}
        >
          {accept}
        </Item>
      )}
      {(active || ticket === undefined) && requestedTicket !== reference && (
        <Item
          disabled={actions.pending || !!askReason}
          reason={askReason}
          onSelect={actions.askForChange}
        >
          {sendBack}
        </Item>
      )}
      {failure?.action === "retry" && (
        <Item
          onSelect={(event) => {
            event.preventDefault();
            void retry();
          }}
        >
          Retry loading ticket
        </Item>
      )}
    </>
  );
}

function InboxRowMenu({
  reference,
  read,
  opens,
  disabledReason,
  onOpen,
  onMark,
  onSnooze,
  onDismiss,
  ticketActions,
  reviewActions,
  onDismissReminder,
  openPlan,
  movePlan,
}: {
  reference: string | null;
  read: boolean;
  opens: boolean;
  disabledReason: string | null | undefined;
  onOpen: () => void;
  onMark: () => void;
  onSnooze: ((choice: SnoozeChoice) => void) | undefined;
  onDismiss: (() => void) | undefined;
  openPlan?: (() => void) | undefined;
  movePlan?: { run: () => void; pending: boolean };
} & InboxRowActions) {
  const { Item, Separator, Shortcut, Meta, Sub, SubTrigger, SubContent } =
    useMenuParts();
  const reason = disabledReason ?? undefined;
  const now = new Date();
  return (
    <>
      {opens && (
        <Item onSelect={onOpen}>
          <ArrowUpRight aria-hidden="true" />
          {ticketActions ? "Open ticket" : "Open"}
          <Shortcut>↵</Shortcut>
        </Item>
      )}
      {openPlan && (
        <Item onSelect={openPlan}>
          <ArrowUpRight aria-hidden="true" />
          Open Plan
        </Item>
      )}
      {reference && reviewActions && (
        <InboxReviewMenu
          reference={reference}
          actions={reviewActions}
          reason={reason}
        />
      )}
      {ticketActions && reference && !onDismiss && !onSnooze && (
        <TodayMenuItem kind="ticket" id={reference} />
      )}
      {movePlan && (
        <Item
          disabled={!!reason || movePlan.pending}
          reason={reason}
          onSelect={movePlan.run}
        >
          Move all to Done
        </Item>
      )}
      {onDismissReminder && (
        <Item disabled={!!disabledReason} onSelect={onDismissReminder}>
          Dismiss reminder
        </Item>
      )}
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
      <Item
        disabled={!!disabledReason}
        {...(reason && { reason })}
        onSelect={onMark}
      >
        {read ? <Mail aria-hidden="true" /> : <MailOpen aria-hidden="true" />}
        {read ? "Mark as unread" : "Mark as read"}
        <Shortcut>{shortcutLabel("inbox-read")}</Shortcut>
      </Item>
      {reference && (
        <>
          <Separator />
          <TodayTicketCopy reference={reference} />
        </>
      )}
      {onDismiss && (
        <Item disabled={!!disabledReason} reason={reason} onSelect={onDismiss}>
          Dismiss
        </Item>
      )}
    </>
  );
}

/**
 * One Inbox row, in the triage row anatomy (S08): unread dot, kind icon,
 * mono Reference and title; the summary on line two; the relative time at
 * the end, with the exact time in its tooltip. Actions overlay the time on
 * hover or focus. E marks the focused row read or unread; H snoozes it.
 */
const InboxRow = memo(function InboxRow({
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
  ticketActions,
  reviewActions,
  onDismissReminder,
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
} & InboxRowActions) {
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
            ticketActions={ticketActions}
            reviewActions={reviewActions}
            onDismissReminder={onDismissReminder}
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
});

const InboxEntryRow = memo(function InboxEntryRow({
  entry,
  row,
  currentRead,
  reviewStatus,
  reviewOwn,
  isNeedsYou,
  sourceEntries,
  arriving,
  current,
  blocked,
  pending,
  old,
  reviewNumber,
  canDismissReminder,
  hasOpenRun,
  onOpenEntry,
  onMarkIds,
  onSnoozeEntry,
  onDismissReviews,
  onDismissRun,
  onDismissReminder,
  onOpenReviewSource,
  onCompleteReview,
  onAskForChange,
}: {
  entry: Entry;
  row: Entry[];
  currentRead: boolean;
  reviewStatus: string | undefined;
  reviewOwn: { id: string; name: string; color: string } | undefined;
  isNeedsYou: boolean;
  sourceEntries: Parameters<typeof summarize>[1];
  arriving: boolean;
  current: boolean;
  blocked: string | null;
  pending: boolean;
  old: boolean;
  reviewNumber: number | undefined;
  canDismissReminder: boolean;
  hasOpenRun: boolean;
  onOpenEntry: (entry: Entry) => void;
  onMarkIds: (ids: number[], read: boolean) => void;
  onSnoozeEntry: (entry: Entry, choice: SnoozeChoice) => Promise<void>;
  onDismissReviews: (items: readonly Entry[]) => void;
  onDismissRun: (entry: Entry) => void;
  onDismissReminder: (entry: Entry) => void;
  onOpenReviewSource: (url: string) => void;
  onCompleteReview: (
    entry: Entry,
    changed: (ticket: Ticket) => Promise<void>,
    shown?: Ticket,
  ) => void;
  onAskForChange: (entry: Entry) => void;
}) {
  const noun = entryNoun(entry);
  const reviewActions: InboxRowActions["reviewActions"] =
    entry.review_cycle &&
    entry.to_value === "In review" &&
    reviewNumber !== undefined
      ? {
          number: reviewNumber,
          pending,
          openSource: onOpenReviewSource,
          complete: (changed, shown) => onCompleteReview(entry, changed, shown),
          askForChange: () => onAskForChange(entry),
        }
      : undefined;
  const action = entry.review_cycle ? (
    <span className="inbox-review-actions">
      {old && (
        <Button
          variant="ghost"
          size="compact"
          disabled={!!blocked || pending}
          onClick={() => onDismissReviews([entry])}
        >
          Dismiss
        </Button>
      )}
      <Button
        variant="secondary"
        size="compact"
        onClick={() => onOpenEntry(entry)}
      >
        {entry.to_value === "In review" ? "Review" : "Open"}
      </Button>
    </span>
  ) : entry.run_needs_you && hasOpenRun ? (
    <Button
      variant="outline"
      size="sm"
      data-inbox-primary
      onClick={() => onOpenEntry(entry)}
    >
      Fix
    </Button>
  ) : undefined;
  const onDismiss = entry.review_cycle
    ? () => onDismissReviews([entry])
    : entry.run_needs_you
      ? () => onDismissRun(entry)
      : undefined;
  return (
    <InboxRow
      arriving={arriving}
      reference={entry.reference || null}
      ticketActions={!!entry.reference && entry.kind !== "automation_run"}
      reviewActions={reviewActions}
      title={entry.title}
      summary={
        reviewStatus && reviewStatus !== "In review" ? (
          <>Review resolved · {reviewOwn?.name ?? reviewStatus}</>
        ) : isNeedsYou && entry.kind === "status" ? (
          <>
            <span className="inbox-agent-name">{entry.editing_agent}</span>{" "}
            moved it to {entry.to_project_status?.name ?? "In review"}, waiting
            for you
          </>
        ) : entry.kind === "activity" &&
          !entry.deleted &&
          entry.editing_agent ? (
          <>
            <span className="inbox-agent-name">{entry.editing_agent}</span>:{" "}
            {progressBrief(entry.to_value)}
          </>
        ) : (
          summarize(entry, sourceEntries)
        )
      }
      icon={
        <EntryIcon
          entry={
            reviewStatus
              ? {
                  ...entry,
                  to_value: reviewStatus,
                  to_project_status: reviewOwn,
                }
              : entry
          }
        />
      }
      read={currentRead}
      more={row.length - 1}
      timestamp={entry.timestamp}
      current={current}
      markLabel={`Mark ${entry.reference || entry.title} ${noun} ${currentRead ? "unread" : "read"}`}
      onOpen={() => onOpenEntry(entry)}
      action={action}
      {...(onDismiss && { onDismiss })}
      disabledReason={blocked}
      onMark={() =>
        onMarkIds(
          row.map(({ id }) => id),
          !currentRead,
        )
      }
      {...(entry.kind === "reminder" && {
        onDismissReminder: canDismissReminder
          ? () => onDismissReminder(entry)
          : undefined,
        onSnooze: (choice: SnoozeChoice) => void onSnoozeEntry(entry, choice),
        snooze: (request: number) => (
          <Snooze
            entry={entry}
            openRequest={request}
            disabled={!!blocked || pending}
            snooze={(choice) => onSnoozeEntry(entry, choice)}
          />
        ),
      })}
    />
  );
});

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
  const rawAttention = useInboxAttention()!;
  const hasTimeSensitive =
    rawAttention.reminders.size > 0 ||
    rawAttention.entries.some((entry) => Boolean(entry.review_cycle)) ||
    rawAttention.waitingChats.some(
      (chat) =>
        chat.problem === "usage_limit" && chat.limit_resets_at !== undefined,
    ) ||
    rawAttention.chats.some(
      (chat) =>
        (chat.problem === "usage_limit" &&
          chat.limit_resets_at !== undefined) ||
        Boolean(chat.today_answer),
    );
  const liveNow = useNowSelector((tick) =>
    hasTimeSensitive ? tick : startOfLocalDay(new Date(tick)),
  );
  const attention = useMemo(
    () => ({
      ...rawAttention,
      ...projectInboxAttention(rawAttention, liveNow),
    }),
    [rawAttention, liveNow],
  );
  const triage = useInboxTriage();
  const [held, setHeld] = useState<Attention | null>(null);
  const [heldSync, setHeldSync] = useState<SyncEntry[] | null>(null);
  const [heldTime, setHeldTime] = useState<number | null>(null);
  const arrivalHold = useHeldArrivals();
  const known = arrivalHold.held;
  const snapshot = useMemo(() => {
    if (!held) return attention;
    const currentReviewIds = new Set(
      attention.entries
        .filter((entry) => entry.review_cycle)
        .map((entry) => entry.id),
    );
    const waitingById = new Map(
      attention.waitingChats.map((chat) => [chat.id, chat]),
    );
    const currentVisits = new Set(
      attention.needsInfo?.map(({ visit }) => visit),
    );
    const needsInfo = held.needsInfo?.filter(({ visit }) =>
      currentVisits.has(visit),
    );
    return {
      ...held,
      needsInfo,
      needsCount:
        held.needsCount -
        (held.needsInfo?.length ?? 0) +
        (needsInfo?.length ?? 0),
      entries: held.entries.filter(
        (entry) => !entry.review_cycle || currentReviewIds.has(entry.id),
      ),
      waitingChats: held.waitingChats.filter((chat) => {
        if (!askingChat(chat)) return true;
        const current = waitingById.get(chat.id);
        return current !== undefined && askingChat(current);
      }),
    };
  }, [held, attention]);
  const projection = useMemo(
    () =>
      known
        ? {
            ...snapshot,
            entries: snapshot.entries.filter(({ id }) =>
              known.has(`entry:${id}`),
            ),
            waitingChats: snapshot.waitingChats.filter(({ id }) =>
              known.has(`chat:${id}`),
            ),
          }
        : snapshot,
    [snapshot, known],
  );
  const chats = useChatClient();
  const chatFeature = useChatRequests();
  const now = heldTime ?? liveNow;
  const [pages, setPages] = useState(1);
  // Attention never disappears behind update paging, even when its event is old.
  const {
    urgent,
    older,
    updateRows,
    shownRows,
    hiddenRows,
    folded,
    entries,
    hiddenCounts,
    nowDate,
  } = useMemo(() => {
    const at = new Date(now);
    const urgentItems: Entry[] = [];
    const olderItems: Entry[] = [];
    const updateItems: Entry[] = [];
    for (const entry of projection.entries) {
      const isUrgent = needsYou(entry, projection, at);
      const isOlder = olderReview(entry, at);
      if (isUrgent) urgentItems.push(entry);
      if (isOlder) olderItems.push(entry);
      if (!isUrgent && !isOlder) updateItems.push(entry);
    }
    // Folded before paged, so a page is fifty rows and a row holds every update.
    const allUpdateRows = foldRows(updateItems, at);
    const visibleRows = allUpdateRows.slice(0, pages * PAGE_SIZE);
    const pagedOutRows = allUpdateRows.slice(pages * PAGE_SIZE);
    const foldedMap = new Map(allUpdateRows.map((row) => [row[0]!.id, row]));
    const visibleEntries = [
      ...urgentItems,
      ...visibleRows.flatMap((row) => row),
    ];
    // Everything is loaded; only the rows are paged. Headings count them all.
    const hidden = new Map<string, number>();
    for (const entry of pagedOutRows.flat()) {
      const group = attentionGroup(entry, at);
      hidden.set(group, (hidden.get(group) ?? 0) + 1);
    }
    return {
      urgent: urgentItems,
      older: olderItems,
      updateRows: allUpdateRows,
      shownRows: visibleRows,
      hiddenRows: pagedOutRows,
      folded: foldedMap,
      entries: visibleEntries,
      hiddenCounts: hidden,
      nowDate: at,
    };
  }, [projection, now, pages]);
  const rowEntries = (entry: Entry) => folded.get(entry.id) ?? [entry];
  /** Whether this selection is the row's: any of its updates counts. */
  const inRow = (row: TriageSelection, id: string) =>
    row.kind === "entry"
      ? rowEntries(row.entry).some((one) => id === `entry:${one.id}`)
      : triageId(row) === id;
  const more = hiddenRows.length > 0;
  const [expandedPlans, setExpandedPlans] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const [olderOpen, setOlderOpen] = useState(false);
  const [reviewFailures, setReviewFailures] = useState<
    ReadonlyMap<number, FailureDescription>
  >(() => new Map());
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
  const openPlan = useContext(PlanNavigation);
  // One row for each Plan's report that waits for your answer.
  const reports = useRead(waitingPlanReportsRead, null, { active }).value ?? [];
  // J and K stand on a report's row too; nothing opens beside it, as the report
  // is read on its Plan.
  const [reportAt, setReportAt] = useState<string | null>(null);
  const wrote = useWrote();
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
  function dismissReviews(items: readonly Entry[]) {
    const ids = items.flatMap((entry) =>
      entry.review_cycle ? [entry.review_cycle.id] : [],
    );
    if (blocked || !ids.length) return;
    const batches = Array.from(
      { length: Math.ceil(ids.length / MARK_BATCH) },
      (_, index) => ({
        ids: ids.slice(index * MARK_BATCH, (index + 1) * MARK_BATCH),
        request: crypto.randomUUID(),
        undo: crypto.randomUUID(),
      }),
    );
    const stay = items.every((entry) => entry.to_value === "In review")
      ? "In review"
      : "where they are";
    void perform(
      ids.length === 1
        ? `Dismissed. The ticket stays ${stay === "In review" ? stay : "where it is"}`
        : `Dismissed ${ids.length} reviews. The tickets stay ${stay}`,
      async () => {
        for (const batch of batches)
          await inboxClient.dismissReviews(batch.ids, true, batch.request);
      },
      async () => {
        for (const batch of batches)
          await inboxClient.dismissReviews(batch.ids, false, batch.undo);
      },
      "dismiss the reviews",
    );
  }

  function completeReviews(
    items: readonly Entry[],
    single?: {
      changed: (ticket: Ticket) => Promise<void>;
      shown?: Ticket | undefined;
      advance: () => void;
    },
  ) {
    if (blocked || pending) return;
    const attempts = items.map((entry) => ({
      entry,
      reviewNumber: selectedReviewNumber(entry, attention),
      request: crypto.randomUUID(),
      undo: crypto.randomUUID(),
    }));
    const moved = new Map<
      number,
      Awaited<ReturnType<typeof completeReviewOutcome>>
    >();
    void perform(
      () => {
        const destinations = new Set(
          [...moved.values()].map(({ ticket }) => statusWord(ticket)),
        );
        const destination = [...destinations].join(", ");
        return `Moved ${plural(moved.size, "ticket")} to ${destination}`;
      },
      async () => {
        const failures = new Map<number, FailureDescription>();
        for (const { entry, reviewNumber, request } of attempts) {
          if (moved.has(entry.id)) continue;
          const action = `move ${entry.reference} to Done`;
          try {
            const current =
              reviewNumber !== undefined
                ? (single?.shown ?? (await client.showTicket(entry.reference)))
                : null;
            const reason =
              reviewCompletionReason(current ?? undefined, reviewNumber) ??
              (outdatedCheck(current) ? `${CHANGED_AFTER_CHECK}.` : null);
            if (reason || reviewNumber === undefined || !current) {
              failures.set(entry.id, {
                ...describeFailure(null, action),
                sentence: reason ?? "The review changed.",
              });
              continue;
            }
            moved.set(
              entry.id,
              await completeReviewOutcome(current, reviewNumber, request),
            );
          } catch (reason) {
            if (single) throw reason;
            failures.set(entry.id, describeFailure(reason, action));
          }
        }
        setReviewFailures((previous) => {
          const next = new Map(previous);
          for (const { entry } of attempts) next.delete(entry.id);
          for (const [id, failure] of failures) next.set(id, failure);
          return next;
        });
        if (!moved.size) throw new Error("Open the reviews for details.");
        const ticket = moved.get(items[0]!.id)?.ticket;
        if (single && ticket) {
          single.advance();
          await single.changed(ticket);
        }
      },
      async () => {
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
        const failed = restored.find((result) => result.status === "rejected");
        if (failed) throw failed.reason;
        const result = restored[0];
        if (single && result?.status === "fulfilled" && result.value)
          await single.changed(result.value);
      },
      single
        ? `move ${items[0]!.reference} to Done`
        : "move the reviews to Done",
    );
  }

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
  function dismissReminder(entry: Entry) {
    if (blocked || pending) return;
    const reference = entry.reference;
    const expected = entry.to_value;
    const request = crypto.randomUUID();
    const undo = crypto.randomUUID();
    let ticked = false;
    void perform(
      `Dismissed reminder for ${reference}`,
      async () => {
        ticked =
          (await todayClient.changeReminder(
            { reference, expected, due_at: null, tick_joined: true },
            null,
            request,
          )) !== null;
      },
      async () => {
        await todayClient.changeReminder(
          { reference, expected: null, due_at: expected },
          ticked ? { operation: "undo", request_id: request } : null,
          undo,
        );
      },
      "dismiss the reminder",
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
  const syncShown = useMemo(
    () =>
      (heldSync ?? sync.entries).filter(
        ({ id }) => !known || known.has(`sync:${id}`),
      ),
    [heldSync, sync.entries, known],
  );
  // What is waiting behind "N new": live, and not in the list as shown.
  const { newCount, newNeedsYou } = useMemo(() => {
    if (!held && !known) return { newCount: 0, newNeedsYou: 0 };
    const listed = new Set([
      ...projection.entries.map(({ id }) => `entry:${id}`),
      ...projection.waitingChats.map(({ id }) => `chat:${id}`),
      ...(projection.needsInfo?.map(({ visit }) => `question:${visit}`) ?? []),
      ...syncShown.map(({ id }) => `sync:${id}`),
    ]);
    const newEntries = attention.entries.filter(
      ({ id }) => !listed.has(`entry:${id}`),
    );
    const newChats = attention.waitingChats.filter(
      ({ id }) => !listed.has(`chat:${id}`),
    );
    const newQuestions =
      attention.needsInfo?.filter(
        ({ visit }) => !listed.has(`question:${visit}`),
      ) ?? [];
    const liveAt = new Date(liveNow);
    return {
      newCount:
        newEntries.length +
        newChats.length +
        newQuestions.length +
        sync.entries.filter(({ id }) => !listed.has(`sync:${id}`)).length,
      newNeedsYou: countInboxNeeds(
        newEntries,
        newChats,
        { ...attention, needsInfo: newQuestions },
        liveAt,
      ),
    };
  }, [held, known, projection, syncShown, attention, sync.entries, liveNow]);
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
  const attentionReadById = useMemo(
    () => new Map(attention.entries.map((entry) => [entry.id, entry.read])),
    [attention.entries],
  );
  const syncReadById = useMemo(
    () => new Map(sync.entries.map((entry) => [entry.id, entry.read])),
    [sync.entries],
  );
  const waitingChatById = useMemo(
    () => new Map(attention.waitingChats.map((chat) => [chat.id, chat])),
    [attention.waitingChats],
  );
  const activeChatById = useMemo(
    () => new Map(attention.chats.map((chat) => [chat.id, chat])),
    [attention.chats],
  );
  const unreadShown = useMemo(
    () => entries.filter((e) => !(attentionReadById.get(e.id) ?? e.read)),
    [entries, attentionReadById],
  );
  const unreadSync = useMemo(
    () =>
      syncShown
        .filter((e) => !(syncReadById.get(e.id) ?? e.read))
        .map((e) => e.id),
    [syncShown, syncReadById],
  );
  // A conflict still waiting for review needs you as much as an approval does.
  const unreadConflicts = useMemo(() => {
    const unreadSyncSet = new Set(unreadSync);
    return syncShown.some((e) => e.conflict && unreadSyncSet.has(e.id));
  }, [syncShown, unreadSync]);
  // A held row shows what the Chat is now, not what it was when held: the
  // live waiting list, then the live active list (a Chat that resumed has left
  // the first), and the held value only for one in neither (an archived Chat).
  const currentChat = (chat: ChatSummary) =>
    waitingChatById.get(chat.id) ?? activeChatById.get(chat.id) ?? chat;
  const chatUnseen = (chat: ChatSummary) => currentChat(chat).status.unseen;
  const unreadWaiting = projection.waitingChats.filter(chatUnseen);
  const unreadCount =
    unreadShown.length + unreadSync.length + unreadWaiting.length;
  // Many records from one sync share a group, so they do not bury the rest.
  const conflicts = useMemo(
    () => syncShown.filter((entry) => entry.conflict),
    [syncShown],
  );
  const together = conflicts.length > GROUPED_CONFLICTS;
  const [allConflicts, setAllConflicts] = useState(false);
  const grouped = useMemo(() => {
    const map = new Map<string, (Entry | SyncEntry)[]>([
      ["Needs you", []],
      [OLDER_REVIEWS, []],
      [CONFLICT_GROUP, []],
      ["Updates", []],
      ["Earlier", []],
    ]);
    for (const entry of [
      ...urgent,
      ...older,
      ...shownRows.map((row) => row[0]!),
      ...syncShown,
    ].sort((a, b) => b.timestamp.localeCompare(a.timestamp))) {
      const group =
        together && "summary" in entry && entry.conflict
          ? CONFLICT_GROUP
          : "summary" in entry
            ? entry.conflict
              ? "Needs you"
              : attentionGroup(entry, nowDate)
            : olderReview(entry, nowDate)
              ? OLDER_REVIEWS
              : needsYou(entry, projection, nowDate)
                ? "Needs you"
                : attentionGroup(entry, nowDate);
      map.get(group)?.push(entry);
    }
    map.get("Needs you")?.sort((a, b) => {
      const priority = (entry: Entry | SyncEntry) => {
        if ("kind" in entry && entry.kind === "reminder") return 2;
        return "kind" in entry && entry.kind === "status" ? 1 : 0;
      };
      return (
        priority(a) - priority(b) ||
        (priority(a) === 0 ? a.timestamp.localeCompare(b.timestamp) : 0)
      );
    });
    return map;
  }, [urgent, older, shownRows, syncShown, together, nowDate, projection]);
  const isRead = (entry: Entry) =>
    attentionReadById.get(entry.id) ?? entry.read;
  const groups = [...grouped].filter(
    ([group, items]) =>
      items.length ||
      (group === "Needs you" &&
        (projection.waitingChats.length ||
          projection.needsInfo?.length ||
          reports.length)),
  );
  const planReviews = reviewsByPlan(urgent);
  const olderPlanReviews = reviewsByPlan(older);
  const planGroups = (group: string) =>
    group === OLDER_REVIEWS ? olderPlanReviews : planReviews;
  const orderedGroups = groups.map(
    ([group, items]) =>
      [
        group,
        group === "Needs you"
          ? mergeWaitingChats(items, projection.waitingChats, now, attention)
          : group === CONFLICT_GROUP && !allConflicts
            ? items.slice(0, GROUPED_CONFLICTS)
            : items,
        items,
      ] as const,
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
    ...orderedGroups.flatMap(([group, items]) =>
      group === OLDER_REVIEWS && !olderOpen
        ? []
        : items.flatMap<TriageSelection>((entry) => {
            if ("chat" in entry)
              return [{ kind: "chat" as const, chat: entry.chat }];
            if ("summary" in entry) return [];
            const id = entry.review_cycle?.plan_id;
            const members = id
              ? (group === OLDER_REVIEWS ? olderPlanReviews : planReviews).get(
                  id,
                )
              : undefined;
            if (members && members[0]?.id !== entry.id) return [];
            return (members ?? [entry]).map((one) => ({
              kind: "entry" as const,
              entry: one,
            }));
          }),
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
    setReportAt(null);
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
  const onOpenEntry = useSteady((entry: Entry) =>
    openSelection({ kind: "entry", entry }),
  );
  const onMarkIds = useSteady((ids: number[], read: boolean) => {
    void mark(ids, read);
  });
  const onSnoozeEntry = useSteady((entry: Entry, choice: SnoozeChoice) =>
    snooze(entry, choice),
  );
  const onDismissReviews = useSteady((items: readonly Entry[]) =>
    dismissReviews(items),
  );
  const onDismissRun = useSteady((entry: Entry) => {
    void perform("Dismissed", async () => {
      await automationsClient.dismissRun(entry.from_value);
      setHeld(
        (value) =>
          value && {
            ...value,
            entries: value.entries.map((one) =>
              one.id === entry.id
                ? {
                    ...one,
                    read: true,
                    run_needs_you: false,
                  }
                : one,
            ),
          },
      );
    });
  });
  const onDismissReminder = useSteady((entry: Entry) => dismissReminder(entry));
  const onOpenReviewSource = useSteady((url: string) => {
    void perform(
      "",
      () => browserClient.openExternalUrl(url),
      undefined,
      "open the review at its source",
    );
  });
  function nextReviewInPlan(entry: Entry) {
    const id = entry.review_cycle?.plan_id;
    const plan =
      id &&
      (olderReview(entry, new Date(now)) ? olderPlanReviews : planReviews).get(
        id,
      );
    if (!plan) return;
    const index = plan.findIndex((item) => item.id === entry.id);
    const next = plan[index + 1] ?? plan[0];
    if (next && next.id !== entry.id) return next;
  }
  function advancePlanReview(entry: Entry) {
    const next = nextReviewInPlan(entry);
    if (next) openSelection({ kind: "entry", entry: next });
  }
  const onCompleteReview = useSteady(
    (
      entry: Entry,
      changed: (ticket: Ticket) => Promise<void>,
      shown?: Ticket,
    ) => {
      const isCurrent = guardSelection();
      completeReviews([entry], {
        changed,
        shown,
        advance: () => {
          if (isCurrent()) advancePlanReview(entry);
        },
      });
    },
  );
  const onAskForChange = useSteady((entry: Entry) =>
    openSelection(
      { kind: "entry", entry, askForChange: true },
      undefined,
      false,
    ),
  );
  function reviewMenu(entry: Entry) {
    const number = selectedReviewNumber(entry, attention);
    if (number === undefined || entry.to_value !== "In review") return;
    return {
      number,
      pending,
      openSource: onOpenReviewSource,
      complete: (changed: (ticket: Ticket) => Promise<void>, shown?: Ticket) =>
        onCompleteReview(entry, changed, shown),
      askForChange: () => onAskForChange(entry),
    };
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
    // Reports stand above every other row that waits for you.
    const at = reports.findIndex((report) => report.report === reportAt);
    const row = selected
      ? queue.findIndex((item) => inRow(item, triageId(selected)))
      : -1;
    const index = row >= 0 ? reports.length + row : at;
    const to = index < 0 ? 0 : index + direction;
    const report = reports[to];
    const next = queue[to - reports.length];
    try {
      const fresh = (await attention.readLatest?.(isCurrentVisit)) ?? attention;
      if (!isCurrentVisit()) return;
      // Stepping on is the person asking for the list as it is now.
      arrivalHold.release();
      if (report) {
        setReportAt(report.report);
        triage?.choose(null);
        select(null);
        document
          .querySelector<HTMLElement>(`[data-report="${report.report}"]`)
          ?.focus();
      } else if (next) {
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
    const entry = selected?.kind === "entry" ? selected.entry : null;
    triage?.registerPlanReview?.(
      advancePlanReview,
      entry && nextReviewInPlan(entry) ? entry.id : null,
    );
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
        target.matches(".inbox-ticket, #inbox-heading"),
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
  function renderWaitingChat(heldChat: ChatSummary) {
    const chat = currentChat(heldChat);
    const answer = delegatedAnswer(chat, now, attention);
    const turn = chat.status.attention_turn ?? answer?.turn;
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
            <span className="sr-only">, {chat.harness_name},</span>
          </>
        }
        summary={answer ? "Answered" : <ChatStatus status={chat.status} />}
        icon={
          <HarnessMark
            harness={chat.harness_id ?? ""}
            name={chat.harness_name}
            decorative
          />
        }
        read={!chatUnseen(chat)}
        timestamp={answer?.ended_at ?? chat.updated_at}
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
              {answer ? "Read answer" : resume ? "Continue" : "Fix"}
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
  }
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
        titleId="inbox-heading"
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
          !reports.length &&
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
        {orderedGroups.map(([group, ordered, items]) => (
          <section
            key={group}
            className={group === CONFLICT_GROUP ? "inbox-conflicts" : undefined}
            aria-labelledby={`inbox-group-${slug(group)}`}
          >
            <h2 id={`inbox-group-${slug(group)}`} data-sticky-group-heading>
              {(group === "Needs you" || group === CONFLICT_GROUP) && (
                <StatusDot tone="attention" size={6} />
              )}
              {group === OLDER_REVIEWS ? (
                <Button
                  type="button"
                  variant="ghost"
                  size="compact"
                  aria-expanded={olderOpen}
                  aria-controls="older-review-rows"
                  onClick={() => setOlderOpen((open) => !open)}
                >
                  {group}
                </Button>
              ) : (
                group
              )}
              <Count>
                {group === "Needs you"
                  ? countInboxNeeds(
                      urgent,
                      projection.waitingChats,
                      projection,
                      new Date(now),
                    ) +
                    items.filter((item) => "summary" in item).length +
                    reports.length
                  : items.reduce(
                      (total, item) =>
                        total +
                        ("summary" in item
                          ? 1
                          : item.review_cycle?.plan_id
                            ? Number(
                                planGroups(group).get(
                                  item.review_cycle.plan_id,
                                )?.[0]?.id === item.id,
                              )
                            : rowEntries(item).length),
                      0,
                    ) + (hiddenCounts.get(group) ?? 0)}
              </Count>
              {group === OLDER_REVIEWS && olderOpen && (
                <Button
                  variant="ghost"
                  size="compact"
                  disabled={!!blocked || pending}
                  onClick={() => dismissReviews(older)}
                >
                  Dismiss all
                </Button>
              )}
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
            <ul
              className="inbox-entries"
              id={group === OLDER_REVIEWS ? "older-review-rows" : undefined}
              hidden={group === OLDER_REVIEWS && !olderOpen}
            >
              {group === "Needs you" &&
                reports.map((report) => (
                  <WaitingReportRow
                    key={report.report}
                    report={report}
                    current={!triage?.selection && reportAt === report.report}
                    disabledReason={blocked}
                    onReview={() => openPlan?.(report.plan_id)}
                    onMark={(read, reportedAt) => {
                      const write = (seen: boolean) => async () => {
                        await (
                          seen
                            ? plansClient.markUpdatesRead
                            : plansClient.markUpdatesUnread
                        )(report.plan_id, reportedAt);
                        await wrote();
                      };
                      void perform(
                        `Marked updates ${read ? "read" : "unread"}`,
                        write(read),
                        write(!read),
                      );
                    }}
                  />
                ))}
              {group === "Needs you" &&
                projection.needsInfo?.map((question) => (
                  <WaitingQuestionRow
                    key={question.visit}
                    question={question}
                    current={
                      !triage?.selection && selected === question.reference
                    }
                    onAnswer={() => {
                      selectionVersion.current += 1;
                      triage?.choose(null);
                      select(question.reference);
                    }}
                  />
                ))}
              {ordered.map((e) => {
                if ("chat" in e) return renderWaitingChat(e.chat);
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
                        read: syncReadById.get(e.id) ?? e.read,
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
                const old = group === OLDER_REVIEWS;
                const planId = e.review_cycle?.plan_id;
                const members = planId
                  ? planGroups(group).get(planId)
                  : undefined;
                const groupKey = `${group}:${planId}`;
                const expanded = expandedPlans.has(groupKey);
                if (members && (members.length > 1 || expanded)) {
                  if (members[0]?.id !== e.id) return null;
                  const openReview = (entry: Entry) =>
                    openSelection({ kind: "entry", entry });
                  const showPlan =
                    openPlan && planId ? () => openPlan(planId) : undefined;
                  const moveAll = () => {
                    if (blocked || pending) return;
                    setExpandedPlans((previous) =>
                      new Set(previous).add(groupKey),
                    );
                    completeReviews(members);
                  };
                  return (
                    <li className="inbox-plan-review" key={groupKey}>
                      <ContextMenuTarget
                        label={`${e.review_cycle?.plan_name} review actions`}
                        menu={() => (
                          <InboxRowMenu
                            reference={null}
                            read={members.every(isRead)}
                            opens={false}
                            disabledReason={blocked}
                            onOpen={() => {}}
                            onMark={() =>
                              void mark(
                                members.map(({ id }) => id),
                                !members.every(isRead),
                              )
                            }
                            onSnooze={undefined}
                            onDismiss={() => dismissReviews(members)}
                            openPlan={showPlan}
                            movePlan={{ run: moveAll, pending }}
                          />
                        )}
                      >
                        <div className="inbox-review-heading">
                          <span className="inbox-dot">
                            <UnreadDot read={members.every(isRead)} />
                          </span>
                          <Layers aria-hidden="true" size={16} />
                          <div>
                            <div>{e.review_cycle?.plan_name}</div>
                            <span className="text-muted-foreground">
                              {plural(members.length, "ticket")} waiting for
                              your review
                            </span>
                          </div>
                          {old && (
                            <Button
                              variant="ghost"
                              size="compact"
                              disabled={!!blocked || pending}
                              onClick={() => dismissReviews(members)}
                            >
                              Dismiss
                            </Button>
                          )}
                          <Button
                            variant="secondary"
                            size="compact"
                            aria-expanded={expanded}
                            onClick={() =>
                              setExpandedPlans((previous) => {
                                const next = new Set(previous);
                                if (next.has(groupKey)) next.delete(groupKey);
                                else next.add(groupKey);
                                return next;
                              })
                            }
                          >
                            {expanded ? "Close reviews" : "Review"}
                          </Button>
                        </div>
                      </ContextMenuTarget>
                      {expanded && (
                        <>
                          <ul
                            className="inbox-review-members"
                            aria-label={
                              e.review_cycle?.plan_name ?? "Plan reviews"
                            }
                          >
                            {members.map((entry) => (
                              <ContextMenuTarget
                                key={entry.id}
                                label={`${entry.reference} actions`}
                                menu={() => (
                                  <InboxRowMenu
                                    reference={entry.reference}
                                    read={isRead(entry)}
                                    opens
                                    ticketActions
                                    reviewActions={reviewMenu(entry)}
                                    disabledReason={blocked}
                                    onOpen={() => openReview(entry)}
                                    onMark={() =>
                                      void mark([entry.id], !isRead(entry))
                                    }
                                    onSnooze={undefined}
                                    onDismiss={() => dismissReviews([entry])}
                                  />
                                )}
                              >
                                <li>
                                  <InboxReviewPreview
                                    entry={entry}
                                    reviewNumber={attention.reviewHistoryNumbers?.get(
                                      entry.reference,
                                    )}
                                    onOpen={() => openReview(entry)}
                                    onDismiss={
                                      old
                                        ? () => dismissReviews([entry])
                                        : undefined
                                    }
                                    fallback={
                                      projection.chats.find(
                                        (chat) =>
                                          chat.harness_name ===
                                            entry.editing_agent &&
                                          chat.tickets.some(
                                            ({ reference }) =>
                                              reference === entry.reference,
                                          ),
                                      )?.preview
                                    }
                                    blocked={!!blocked || pending}
                                  />
                                  {reviewFailures.has(entry.id) && (
                                    <FailureAlert
                                      size="compact"
                                      failure={reviewFailures.get(entry.id)!}
                                    />
                                  )}
                                </li>
                              </ContextMenuTarget>
                            ))}
                          </ul>
                          {showPlan && (
                            <Button
                              className="ms-6"
                              variant="ghost"
                              size="compact"
                              onClick={showPlan}
                            >
                              Open Plan
                            </Button>
                          )}
                          <Button
                            className="ms-6"
                            size="compact"
                            disabled={!!blocked || pending}
                            onClick={moveAll}
                          >
                            Move all to Done
                          </Button>
                        </>
                      )}
                    </li>
                  );
                }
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
                  <InboxEntryRow
                    key={e.id}
                    entry={e}
                    row={row}
                    currentRead={currentRead}
                    reviewStatus={reviewStatus}
                    reviewOwn={reviewOwn}
                    isNeedsYou={needsYou(e, projection, nowDate)}
                    sourceEntries={sourceEntries}
                    arriving={arrivals.has(String(e.id))}
                    current={
                      triage
                        ? row.some((one) => selectedId === `entry:${one.id}`)
                        : selected === e.reference
                    }
                    blocked={blocked}
                    pending={pending}
                    old={old}
                    reviewNumber={
                      e.review_cycle
                        ? selectedReviewNumber(e, attention)
                        : undefined
                    }
                    canDismissReminder={
                      e.kind === "reminder" &&
                      attention.reminders.get(e.reference) === e.to_value
                    }
                    hasOpenRun={Boolean(openRun)}
                    onOpenEntry={onOpenEntry}
                    onMarkIds={onMarkIds}
                    onSnoozeEntry={onSnoozeEntry}
                    onDismissReviews={onDismissReviews}
                    onDismissRun={onDismissRun}
                    onDismissReminder={onDismissReminder}
                    onOpenReviewSource={onOpenReviewSource}
                    onCompleteReview={onCompleteReview}
                    onAskForChange={onAskForChange}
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
