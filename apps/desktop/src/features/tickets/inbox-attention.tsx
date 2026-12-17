import { attachments } from "@/lib/api/attachments";
import {
  readReviewRestorations,
  hasReviewRestorations,
  writeReviewRestorations,
  restorationFor,
} from "./inbox-review-restoration";
import { historyClient, type Entry as HistoryEntry } from "@/lib/api/history";
import { InboxAttentionContext, type Attention } from "./use-inbox-attention";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { inboxClient, type Entry } from "@/lib/api/inbox";
import {
  unavailableChatClient,
  useChatClient,
  type ChatSummary,
} from "@/features/chats/client";
import { useChatFeature } from "@/features/chats/use-chats";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { useNow } from "@/lib/use-now";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { waitingChats, needsYou, sameTransition } from "./inboxModel";

type TicketRead = {
  entries: Entry[];
  restoredReviews?: ReadonlyMap<number, HistoryEntry>;
  statuses: ReadonlyMap<string, string>;
  reminders: ReadonlyMap<string, string | null>;
  latestStatusChanges: ReadonlyMap<string, HistoryEntry>;
  loading: boolean;
  error: FailureDescription | null;
};

type ChatRead = {
  waitingChats: ChatSummary[];
  chats: ChatSummary[];
  loading: boolean;
  error: FailureDescription | null;
};

type InboxRead = Omit<Attention, "needsCount" | "reload">;

const emptyTicketRead: TicketRead = {
  entries: [],
  statuses: new Map(),
  reminders: new Map(),
  latestStatusChanges: new Map(),
  loading: true,
  error: null,
};

const emptyChatRead: ChatRead = {
  waitingChats: [],
  chats: [],
  loading: true,
  error: null,
};

function combineInboxRead(ticket: TicketRead, chat: ChatRead): InboxRead {
  return {
    entries: ticket.entries,
    ...(ticket.restoredReviews && { restoredReviews: ticket.restoredReviews }),
    statuses: ticket.statuses,
    reminders: ticket.reminders,
    latestStatusChanges: ticket.latestStatusChanges,
    waitingChats: chat.waitingChats,
    chats: chat.chats,
    loading: ticket.loading || chat.loading,
    error: ticket.error ?? chat.error,
  };
}

/** One shared projection for the list and sidebar; all inputs remain host-owned. */
export function InboxAttentionProvider({
  children,
  revision = 0,
}: {
  children: ReactNode;
  revision?: number;
}) {
  const change = useWorkspaceChange();
  const { revision: chatRevision, workspaceGeneration } = useChatFeature();
  const chats = useChatClient();
  const now = useNow();
  const [attempt, setAttempt] = useState(0);
  const scope = useMemo(
    () => ({ chats, workspaceGeneration }),
    [chats, workspaceGeneration],
  );
  type TicketSnapshot = { scope: typeof scope; read: TicketRead };
  type ChatSnapshot = { scope: typeof scope; read: ChatRead };
  const [ticketSnapshot, setTicketSnapshot] = useState<TicketSnapshot | null>(
    null,
  );
  const [chatSnapshot, setChatSnapshot] = useState<ChatSnapshot | null>(null);
  const publishedTicket = useRef<TicketSnapshot | null>(null);
  const publishedChat = useRef<ChatSnapshot | null>(null);
  const ticketState =
    ticketSnapshot?.scope === scope ? ticketSnapshot.read : emptyTicketRead;
  const chatState =
    chatSnapshot?.scope === scope ? chatSnapshot.read : emptyChatRead;
  const state = combineInboxRead(ticketState, chatState);
  const loadLatestTicket = useRef<
    ((isCurrentVisit: () => boolean) => Promise<TicketRead>) | null
  >(null);
  const loadLatestChat = useRef<
    ((isCurrentVisit: () => boolean) => Promise<ChatRead>) | null
  >(null);

  useEffect(() => {
    let active = true;
    let latest = 0;
    let lastPublished = 0;
    const previous = () => {
      const saved = publishedTicket.current;
      return saved?.scope === scope ? saved.read : emptyTicketRead;
    };

    async function readTicket(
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
      const workspaceId = hasReviewRestorations()
        ? await attachments.workspaceId()
        : null;
      const saved = workspaceId ? readReviewRestorations(workspaceId) : [];
      const current = saved.filter((restored) => {
        const entry = attention.entries.find(
          (item) =>
            item.id === restored.id &&
            item.reference === restored.reference &&
            item.timestamp === restored.originalTimestamp &&
            item.editing_agent === restored.originalAgent,
        );
        const latestChange = latestStatusChanges.get(restored.reference);
        return (
          !!entry &&
          !!latestChange &&
          sameTransition(latestChange, restored.transition) &&
          statuses.get(restored.reference) === "In review"
        );
      });
      if (
        canPruneRestorations() &&
        workspaceId &&
        current.length !== saved.length
      )
        writeReviewRestorations(workspaceId, current);
      return {
        entries: attention.entries,
        restoredReviews: new Map(
          current.map((restored) => [restored.id, restored.transition]),
        ),
        statuses,
        latestStatusChanges,
        reminders,
        loading: false,
        error: null,
      };
    }

    async function loadTicket(isCurrentVisit?: () => boolean) {
      const request = ++latest;
      // A background read can settle while a walk is pending or after it has
      // been abandoned. Once a newer read publishes, this one is obsolete.
      const canPublish = () =>
        active &&
        request > lastPublished &&
        (!isCurrentVisit || (request === latest && isCurrentVisit()));
      const publish = (read: TicketRead) => {
        if (!canPublish()) return;
        lastPublished = request;
        const next = { scope, read };
        publishedTicket.current = next;
        setTicketSnapshot(next);
      };
      try {
        const next = await readTicket(() => request === latest && canPublish());
        publish(next);
        return next;
      } catch (reason) {
        publish({
          ...previous(),
          loading: false,
          error: describeFailure(reason, "load the Inbox"),
        });
        throw reason;
      }
    }
    loadLatestTicket.current = loadTicket;
    void loadTicket().catch(() => {});
    return () => {
      active = false;
    };
  }, [change, revision, attempt, scope]);

  useEffect(() => {
    let active = true;
    let latest = 0;
    let lastPublished = 0;
    const previous = () => {
      const saved = publishedChat.current;
      return saved?.scope === scope ? saved.read : emptyChatRead;
    };

    async function loadChat(isCurrentVisit?: () => boolean): Promise<ChatRead> {
      const request = ++latest;
      const canPublish = () =>
        active &&
        request > lastPublished &&
        (!isCurrentVisit || (request === latest && isCurrentVisit()));
      const publish = (read: ChatRead) => {
        if (!canPublish()) return;
        lastPublished = request;
        const next = { scope, read };
        publishedChat.current = next;
        setChatSnapshot(next);
      };
      try {
        // An Inbox mounted on its own has no Chat client.
        // The Chat overview counts active and archived Chats, never Trash.
        const [activeChats, archivedChats] = await (scope.chats ===
        unavailableChatClient
          ? Promise.resolve<[ChatSummary[], ChatSummary[]]>([[], []])
          : Promise.all([
              scope.chats.listChats("active"),
              scope.chats.listChats("archived"),
            ]));
        const next: ChatRead = {
          waitingChats: waitingChats([...activeChats, ...archivedChats]),
          chats: activeChats,
          loading: false,
          error: null,
        };
        publish(next);
        return next;
      } catch (reason) {
        const prev = previous();
        const next: ChatRead = {
          waitingChats: prev.waitingChats,
          chats: prev.chats,
          loading: false,
          error: describeFailure(reason, "load waiting Chats"),
        };
        publish(next);
        return next;
      }
    }
    loadLatestChat.current = loadChat;
    void loadChat();
    return () => {
      active = false;
    };
  }, [change, revision, attempt, scope, chatRevision]);

  const needsCount =
    state.waitingChats.length +
    state.entries.filter((entry) => needsYou(entry, state, new Date(now)))
      .length;
  return (
    <InboxAttentionContext
      value={{
        ...state,
        needsCount,
        reload: () => setAttempt((value) => value + 1),
        readLatest: async (isCurrentVisit) => {
          const [ticket, chat] = await Promise.all([
            loadLatestTicket.current?.(isCurrentVisit) ?? ticketState,
            loadLatestChat.current?.(isCurrentVisit) ?? chatState,
          ]);
          const fresh = combineInboxRead(ticket, chat);
          return {
            ...fresh,
            needsCount:
              fresh.waitingChats.length +
              fresh.entries.filter((entry) =>
                needsYou(entry, fresh, new Date()),
              ).length,
            reload: () => setAttempt((value) => value + 1),
          };
        },
        restoreReview: async (entry) => {
          // A review without an agent never needed you ("absence never
          // establishes a human", see `needsYou`), so there is nothing to
          // bring back and its Undo has nothing left to record.
          if (entry.editing_agent === null) return;
          const latest = (await historyClient.list(entry.reference))
            .filter((item) => item.kind === "status")
            .at(-1);
          if (!latest || latest.to_value !== "In review")
            throw new Error(
              "The Ticket changed again. Reload the Inbox before retrying Undo.",
            );
          const workspaceId = await attachments.workspaceId();
          const saved = readReviewRestorations(workspaceId).filter(
            (item) => item.id !== entry.id,
          );
          writeReviewRestorations(workspaceId, [
            ...saved,
            restorationFor(entry, latest),
          ]);
          setAttempt((value) => value + 1);
        },
      }}
    >
      {children}
    </InboxAttentionContext>
  );
}
