import { readWorkspaceId } from "@/lib/api/workspace-id";
import { waitingPlanReportsRead } from "@/features/plans/review/reads";
import {
  readReviewRestorations,
  hasReviewRestorations,
  pruneEmptyReviewRestorations,
  writeReviewRestorations,
  restorationFor,
} from "./inbox-review-restoration";
import type { Entry as HistoryEntry } from "@/lib/api/history";
import {
  InboxAttentionContext,
  InboxBadgeContext,
  TicketRemindersContext,
  type Attention,
} from "./use-inbox-attention";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useSteady } from "@/lib/steady";
import {
  inboxClient,
  type Entry,
  type NeedsInfoAttention,
} from "@/lib/api/inbox";
import {
  unavailableChatClient,
  useChatClient,
} from "@/features/chats/client-core";
import type {
  AttentionChats,
  ChatClient,
  ChatSummary,
} from "@/features/chats/client";
import {
  ChatSummaryListContext,
  useChatFeature,
} from "@/features/chats/chat-contexts";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { keepUnchanged, useRead, useVisible } from "@/lib/workspace-reads";
import { useNowSelector } from "@/lib/use-now";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  waitingChats,
  projectInboxAttention,
  sameTransition,
} from "./inboxModel";

type TicketRead = {
  entries: Entry[];
  needsInfo?: readonly NeedsInfoAttention[];
  busyTickets?: ReadonlySet<string>;
  closedChatTickets?: ReadonlySet<string>;
  closedTodayTodos?: ReadonlySet<string>;
  openTodayTicketTodos?: ReadonlySet<string>;
  restoredReviews?: ReadonlyMap<number, HistoryEntry>;
  statuses: ReadonlyMap<string, string>;
  /** The Project status each reviewed ticket shows now. */
  projectStatuses?: ReadonlyMap<
    string,
    { id: string; name: string; color: string }
  >;
  reminders: ReadonlyMap<string, string | null>;
  latestStatusChanges: ReadonlyMap<string, HistoryEntry>;
  reviewHistoryNumbers: ReadonlyMap<string, number>;
  reviewEntryIds: ReadonlyMap<string, number | null>;
  loading: boolean;
  error: FailureDescription | null;
};

type ChatRead = {
  waitingChats: ChatSummary[];
  summaries: AttentionChats | null;
  loading: boolean;
  error: FailureDescription | null;
  listError: FailureDescription | null;
};

type InboxRead = Omit<Attention, "needsCount" | "reload">;

type AttentionScope = {
  chats: ChatClient;
  workspaceGeneration: number | undefined;
};

type ScopedSnapshot<TScope, TRead> = {
  scope: TScope;
  trigger: string;
  read: TRead;
};

const emptyTicketRead: TicketRead = {
  entries: [],
  statuses: new Map(),
  reminders: new Map(),
  latestStatusChanges: new Map(),
  reviewHistoryNumbers: new Map(),
  reviewEntryIds: new Map(),
  loading: true,
  error: null,
};

const emptyChatRead: ChatRead = {
  waitingChats: [],
  summaries: null,
  loading: true,
  error: null,
  listError: null,
};

function combineInboxRead(ticket: TicketRead, chat: ChatRead): InboxRead {
  return {
    entries: ticket.entries,
    ...(ticket.needsInfo && { needsInfo: ticket.needsInfo }),
    ...(ticket.busyTickets && { busyTickets: ticket.busyTickets }),
    ...(ticket.closedChatTickets && {
      closedChatTickets: ticket.closedChatTickets,
    }),
    ...(ticket.closedTodayTodos && {
      closedTodayTodos: ticket.closedTodayTodos,
    }),
    ...(ticket.openTodayTicketTodos && {
      openTodayTicketTodos: ticket.openTodayTicketTodos,
    }),
    ...(ticket.restoredReviews && { restoredReviews: ticket.restoredReviews }),
    statuses: ticket.statuses,
    ...(ticket.projectStatuses && {
      projectStatuses: ticket.projectStatuses,
    }),
    reminders: ticket.reminders,
    latestStatusChanges: ticket.latestStatusChanges,
    reviewHistoryNumbers: ticket.reviewHistoryNumbers,
    reviewEntryIds: ticket.reviewEntryIds,
    waitingChats: chat.waitingChats,
    chats: chat.summaries?.active ?? [],
    loading: ticket.loading || chat.loading,
    error: ticket.error ?? chat.error,
  };
}

async function readTicket(
  _scope: AttentionScope,
  canPruneRestorations: () => boolean,
): Promise<TicketRead> {
  const attention = await inboxClient.attention();
  const statuses = new Map(
    attention.reviews.map((review) => [review.reference, review.status]),
  );
  const latestStatusChanges = new Map<string, HistoryEntry>(
    attention.reviews.flatMap((review) =>
      review.latest_status_change
        ? [[review.reference, review.latest_status_change] as const]
        : [],
    ),
  );
  const reminders = new Map(
    attention.reminders.map(
      (reminder) => [reminder.reference, reminder.due_at] as const,
    ),
  );
  if (canPruneRestorations()) pruneEmptyReviewRestorations();
  const workspaceId = hasReviewRestorations() ? await readWorkspaceId() : null;
  const saved = workspaceId ? readReviewRestorations(workspaceId) : [];
  const currentTransitions = new Map(
    attention.reviews.map(({ reference, current_review_transition }) => [
      reference,
      current_review_transition,
    ]),
  );
  const current = saved.filter((restored) => {
    const entry = attention.entries.find(
      (item) =>
        item.id === restored.id &&
        item.reference === restored.reference &&
        item.timestamp === restored.originalTimestamp &&
        item.editing_agent === restored.originalAgent,
    );
    const latestChange = currentTransitions.get(restored.reference);
    return (
      !!entry &&
      !!latestChange &&
      sameTransition(latestChange, restored.transition) &&
      statuses.get(restored.reference) === "In review"
    );
  });
  if (canPruneRestorations() && workspaceId && current.length !== saved.length)
    writeReviewRestorations(workspaceId, current);
  return {
    entries: attention.entries,
    ...(attention.needs_info && { needsInfo: attention.needs_info }),
    busyTickets: new Set(attention.busy_tickets),
    closedChatTickets: new Set(attention.closed_chat_tickets),
    ...(attention.closed_today_todos && {
      closedTodayTodos: new Set(attention.closed_today_todos),
    }),
    ...(attention.open_today_ticket_todos && {
      openTodayTicketTodos: new Set(attention.open_today_ticket_todos),
    }),
    restoredReviews: new Map(
      current.map((restored) => [restored.id, restored.transition]),
    ),
    statuses,
    projectStatuses: new Map(
      attention.reviews.flatMap(({ reference, project_status }) =>
        project_status ? [[reference, project_status] as const] : [],
      ),
    ),
    latestStatusChanges,
    reviewHistoryNumbers: new Map(
      attention.reviews.flatMap(({ reference, status_history_number }) =>
        status_history_number === undefined
          ? []
          : [[reference, status_history_number] as const],
      ),
    ),
    reviewEntryIds: new Map(
      attention.reviews.flatMap(({ reference, current_review_entry_id }) =>
        current_review_entry_id === undefined
          ? []
          : [[reference, current_review_entry_id] as const],
      ),
    ),
    reminders,
    loading: false,
    error: null,
  };
}

async function readChat(scope: AttentionScope): Promise<ChatRead> {
  // An Inbox mounted on its own has no Chat client.
  // The Chat overview counts active and archived Chats, never Trash.
  const summaries =
    scope.chats === unavailableChatClient
      ? { active: [], archived: [] }
      : await scope.chats.listAttentionChats();
  return {
    waitingChats: waitingChats([...summaries.active, ...summaries.archived]),
    summaries,
    loading: false,
    error: null,
    listError: null,
  };
}

function failedTicket(previous: TicketRead, reason: unknown): TicketRead {
  return {
    ...previous,
    loading: false,
    error: describeFailure(reason, "load the Inbox"),
  };
}

function failedChat(previous: ChatRead, reason: unknown): ChatRead {
  return {
    ...previous,
    loading: false,
    error: describeFailure(reason, "load waiting Chats"),
    listError: describeFailure(reason, "load Chats"),
  };
}

function mapsEqual(
  before: ReadonlyMap<unknown, unknown>,
  next: ReadonlyMap<unknown, unknown>,
): boolean {
  if (before.size !== next.size) return false;
  for (const [key, value] of before) {
    if (!next.has(key)) return false;
    const nextValue = next.get(key);
    if (value !== nextValue && keepUnchanged(value, nextValue) !== value) {
      return false;
    }
  }
  return true;
}

/**
 * What reads the same keeps its object, so nothing that shows it is drawn again.
 * Compare Maps and Sets by contents before sharing the rest of the snapshot.
 */
function keepRead<TRead extends object>(last: TRead, next: TRead): TRead {
  const parts = Object.entries(next).map(([name, value]) => {
    const before = last[name as keyof TRead];
    if (before instanceof Set && value instanceof Set) {
      const unchanged =
        before.size === value.size &&
        [...value].every((item) => before.has(item));
      return [name, unchanged ? before : value];
    }
    if (!(before instanceof Map) || !(value instanceof Map))
      return [name, value];
    return [name, mapsEqual(before, value) ? before : value];
  });
  return keepUnchanged(last, Object.fromEntries(parts)) as TRead;
}

/**
 * Tracks one async read scoped to `scope`, resetting synchronously when `scope`
 * changes and dropping stale or abandoned completions.
 */
function useScopedRead<TScope, TRead extends object>({
  scope,
  empty,
  trigger,
  visible,
  read,
  failed,
  rethrowError = false,
}: {
  scope: TScope;
  empty: TRead;
  trigger: string;
  visible: boolean;
  read: (scope: TScope, canCommit: () => boolean) => Promise<TRead>;
  failed: (previous: TRead, reason: unknown) => TRead;
  rethrowError?: boolean;
}) {
  const [snapshot, setSnapshot] = useState<ScopedSnapshot<
    TScope,
    TRead
  > | null>(null);
  const published = useRef<ScopedSnapshot<TScope, TRead> | null>(null);
  const loadLatest = useRef<
    ((isCurrentVisit: () => boolean) => Promise<TRead>) | null
  >(null);
  const state = snapshot?.scope === scope ? snapshot.read : empty;

  useEffect(() => {
    if (!visible) return;
    let active = true;
    let latest = 0;
    let lastPublished = 0;
    const previous = () => {
      const saved = published.current;
      return saved?.scope === scope ? saved.read : empty;
    };

    async function load(isCurrentVisit?: () => boolean): Promise<TRead> {
      const request = ++latest;
      // A background read can settle while a walk is pending or after it has
      // been abandoned. Once a newer read publishes, this one is obsolete.
      const canPublish = () =>
        active &&
        request > lastPublished &&
        (!isCurrentVisit || (request === latest && isCurrentVisit()));
      const publish = (nextRead: TRead) => {
        if (!canPublish()) return;
        lastPublished = request;
        const kept = keepRead(previous(), nextRead);
        const next = { scope, trigger, read: kept };
        published.current = next;
        setSnapshot((current) =>
          current?.scope === scope && current.read === kept ? current : next,
        );
      };
      try {
        const next = await read(
          scope,
          () => request === latest && canPublish(),
        );
        publish(next);
        return next;
      } catch (reason) {
        const next = failed(previous(), reason);
        publish(next);
        if (rethrowError) throw reason;
        return next;
      }
    }

    loadLatest.current = load;
    const saved = published.current;
    if (saved?.scope !== scope || saved.trigger !== trigger)
      void load().catch(() => {});
    return () => {
      active = false;
      loadLatest.current = null;
    };
  }, [scope, empty, trigger, visible, read, failed, rethrowError]);

  return {
    state,
    readLatest: (isCurrentVisit: () => boolean) =>
      (visible ? loadLatest.current?.(isCurrentVisit) : null) ??
      Promise.resolve(state),
  };
}

/** Shares fresh Chat summaries with Chats and projects attention for Inbox and its badge. */
export function InboxAttentionProvider({
  children,
  revision = 0,
}: {
  children: ReactNode;
  revision?: number;
}) {
  const change = useWorkspaceChange();
  const visible = useVisible();
  const { revision: chatRevision, workspaceGeneration } = useChatFeature();
  const chats = useChatClient();
  const [attempt, setAttempt] = useState(0);
  const [chatAttempt, setChatAttempt] = useState(0);
  const scope = useMemo(
    () => ({ chats, workspaceGeneration }),
    [chats, workspaceGeneration],
  );
  const ticketTrigger = `${change}:${revision}:${attempt}`;
  const chatTrigger = `${ticketTrigger}:${chatRevision}:${chatAttempt}`;
  const ticketRead = useScopedRead({
    scope,
    empty: emptyTicketRead,
    trigger: ticketTrigger,
    visible,
    read: readTicket,
    failed: failedTicket,
    rethrowError: true,
  });
  const chatRead = useScopedRead({
    scope,
    empty: emptyChatRead,
    trigger: chatTrigger,
    visible,
    read: readChat,
    failed: failedChat,
  });
  const state = useMemo(
    () => combineInboxRead(ticketRead.state, chatRead.state),
    [ticketRead.state, chatRead.state],
  );
  const { summaries, listError } = chatRead.state;
  const retryChat = useSteady(() => setChatAttempt((value) => value + 1));
  const hasTimeSensitiveAttention =
    state.reminders.size > 0 ||
    state.entries.some((entry) => Boolean(entry.review_cycle)) ||
    state.waitingChats.some(
      (chat) =>
        chat.problem === "usage_limit" && chat.limit_resets_at !== undefined,
    ) ||
    state.chats.some(
      (chat) =>
        (chat.problem === "usage_limit" &&
          chat.limit_resets_at !== undefined) ||
        Boolean(chat.today_answer),
    );
  const now = useNowSelector((tick) => (hasTimeSensitiveAttention ? tick : 0));
  const reachedQuota = (summaries?.active ?? [])
    .filter(
      (chat) =>
        chat.problem === "usage_limit" &&
        chat.status.rank === "idle" &&
        chat.limit_resets_at !== undefined &&
        chat.limit_resets_at * 1_000 <= now,
    )
    .map(({ id, limit_resets_at }) => `${id}:${limit_resets_at}`)
    .join(",");
  useEffect(() => {
    if (reachedQuota) retryChat();
  }, [reachedQuota, retryChat]);
  const chatList = useMemo(
    () => ({
      summaries,
      error: listError,
      retry: retryChat,
    }),
    [summaries, listError, retryChat],
  );

  const projection = useMemo(
    () => projectInboxAttention(state, now),
    [state, now],
  );
  // A Plan's report waits for you too.
  const reports = useRead(waitingPlanReportsRead, null).value?.length ?? 0;
  const needsCount = projection.needsCount + reports;
  const reload = useSteady(() => setAttempt((value) => value + 1));
  const readLatest = useSteady(async (isCurrentVisit: () => boolean) => {
    const [ticket, chat] = await Promise.all([
      ticketRead.readLatest(isCurrentVisit),
      chatRead.readLatest(isCurrentVisit),
    ]);
    const fresh = combineInboxRead(ticket, chat);
    return {
      ...fresh,
      ...projectInboxAttention(fresh, Date.now()),
      reload,
    };
  });
  const restoreReview = useSteady(
    async (entry: Entry, statusHistoryNumber: number) => {
      // A review without an agent never needed you ("absence never
      // establishes a human", see `needsYou`), so there is nothing to
      // bring back and its Undo has nothing left to record.
      if (entry.review_cycle) {
        setAttempt((value) => value + 1);
        return;
      }
      if (entry.editing_agent === null) return;
      const review = (await inboxClient.attention()).reviews.find(
        ({ reference }) => reference === entry.reference,
      );
      const latest = review?.current_review_transition;
      if (
        !latest ||
        latest.to_value !== "In review" ||
        review?.status_history_number !== statusHistoryNumber
      )
        throw new Error(
          "The Ticket changed again. Reload the Inbox before retrying Undo.",
        );
      const workspaceId = await readWorkspaceId();
      const saved = readReviewRestorations(workspaceId).filter(
        (item) => item.id !== entry.id,
      );
      writeReviewRestorations(workspaceId, [
        ...saved,
        restorationFor(entry, latest),
      ]);
      setAttempt((value) => value + 1);
    },
  );
  const badge = useMemo(
    () => ({ entries: projection.entries, needsCount, reload }),
    [projection.entries, needsCount, reload],
  );
  const attention = useMemo(
    () => ({ ...state, needsCount, reload, readLatest, restoreReview }),
    [state, needsCount, reload, readLatest, restoreReview],
  );
  return (
    <InboxAttentionContext value={attention}>
      <InboxBadgeContext value={badge}>
        <TicketRemindersContext value={state.reminders}>
          <ChatSummaryListContext value={chatList}>
            {children}
          </ChatSummaryListContext>
        </TicketRemindersContext>
      </InboxBadgeContext>
    </InboxAttentionContext>
  );
}
