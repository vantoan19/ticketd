import { attachments } from "@/lib/api/attachments";
import {
  readReviewRestorations,
  hasReviewRestorations,
  writeReviewRestorations,
  restorationFor,
} from "./inbox-review-restoration";
import { historyClient } from "@/lib/api/history";
import { InboxAttentionContext, type Attention } from "./use-inbox-attention";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { inboxClient, type Entry } from "@/lib/api/inbox";
import { client } from "@/lib/api/client";
import {
  unavailableChatClient,
  useChatClient,
  type ChatSummary,
} from "@/features/chats/client";
import { useChatFeature } from "@/features/chats/use-chats";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { useNow } from "@/lib/use-now";
import { describeFailure } from "@/lib/api/describe-failure";
import { waitingChats, needsYou, sameTransition } from "./inboxModel";

type InboxRead = Omit<Attention, "needsCount" | "reload">;

const emptyInbox: InboxRead = {
  entries: [],
  waitingChats: [],
  chats: [],
  statuses: new Map(),
  reminders: new Map(),
  latestStatusChanges: new Map(),
  loading: true,
  error: null,
};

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
  type Snapshot = { scope: typeof scope; read: InboxRead };
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const published = useRef<Snapshot | null>(null);
  const state = snapshot?.scope === scope ? snapshot.read : emptyInbox;
  const loadLatest = useRef<
    ((isCurrentVisit: () => boolean) => Promise<InboxRead>) | null
  >(null);
  useEffect(() => {
    let active = true;
    let latest = 0;
    let lastPublished = 0;
    const previous = () => {
      const saved = published.current;
      return saved?.scope === scope ? saved.read : emptyInbox;
    };

    async function read(
      canPruneRestorations: () => boolean,
    ): Promise<InboxRead> {
      const entries: Entry[] = [];
      for (let offset = 0; ; offset += 100) {
        const page = await inboxClient.list({
          offset,
          limit: 100,
          unreadOnly: false,
        });
        entries.push(...page);
        if (page.length < 100) break;
      }
      const reviewRefs = [
        ...new Set(
          entries
            .filter(
              (e) =>
                e.kind === "status" &&
                e.to_value === "In review" &&
                e.editing_agent !== null &&
                e.editing_agent !== "local-person",
            )
            .map((e) => e.reference),
        ),
      ];
      const reminderRefs = [
        ...new Set(
          entries.filter((e) => e.kind === "reminder").map((e) => e.reference),
        ),
      ];
      const [statuses, reminders, chatRead, histories] = await Promise.all([
        Promise.all(
          reviewRefs.map(
            async (reference) =>
              [reference, (await client.showTicket(reference)).status] as const,
          ),
        ),
        Promise.all(
          reminderRefs.map(
            async (reference) =>
              [reference, await inboxClient.reminder(reference)] as const,
          ),
        ),
        // An Inbox mounted on its own has no Chat client.
        // The Chat overview counts active and archived Chats, never Trash.
        (chats === unavailableChatClient
          ? Promise.resolve<ChatSummary[][]>([[], []])
          : Promise.all([
              chats.listChats("active"),
              chats.listChats("archived"),
            ])
        ).then(
          ([active, archived]) => ({ active, archived, error: null }),
          (reason: unknown) => ({
            active: null,
            archived: null,
            error: describeFailure(reason, "load waiting Chats"),
          }),
        ),
        Promise.all(
          reviewRefs.map(
            async (reference) =>
              [
                reference,
                (await historyClient.list(reference))
                  .filter((entry) => entry.kind === "status")
                  .at(-1),
              ] as const,
          ),
        ),
      ]);
      const workspaceId = hasReviewRestorations()
        ? await attachments.workspaceId()
        : null;
      const saved = workspaceId ? readReviewRestorations(workspaceId) : [];
      const current = saved.filter((restored) => {
        const entry = entries.find(
          (entry) =>
            entry.id === restored.id &&
            entry.reference === restored.reference &&
            entry.timestamp === restored.originalTimestamp &&
            entry.editing_agent === restored.originalAgent,
        );
        const latest = histories.find(
          ([reference]) => reference === restored.reference,
        )?.[1];
        return (
          !!entry &&
          !!latest &&
          sameTransition(latest, restored.transition) &&
          statuses.some(
            ([reference, status]) =>
              reference === restored.reference && status === "In review",
          )
        );
      });
      if (
        canPruneRestorations() &&
        workspaceId &&
        current.length !== saved.length
      )
        writeReviewRestorations(workspaceId, current);
      const summaries = chatRead.active ?? previous().chats;
      const waiting = chatRead.archived
        ? waitingChats([...summaries, ...chatRead.archived])
        : previous().waitingChats;
      return {
        entries,
        restoredReviews: new Map(
          current.map((restored) => [restored.id, restored.transition]),
        ),
        statuses: new Map(statuses),
        latestStatusChanges: new Map(
          histories.flatMap(([reference, entry]) =>
            entry ? [[reference, entry] as const] : [],
          ),
        ),
        reminders: new Map(reminders),
        waitingChats: waiting,
        chats: summaries,
        loading: false,
        error: chatRead.error,
      };
    }

    async function load(isCurrentVisit?: () => boolean) {
      const request = ++latest;
      // A background read can settle while a walk is pending or after it has
      // been abandoned. Once a newer read publishes, this one is obsolete.
      const canPublish = () =>
        active &&
        request > lastPublished &&
        (!isCurrentVisit || (request === latest && isCurrentVisit()));
      const publish = (read: InboxRead) => {
        if (!canPublish()) return;
        lastPublished = request;
        const next = { scope, read };
        published.current = next;
        setSnapshot(next);
      };
      try {
        const next = await read(() => request === latest && canPublish());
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
    loadLatest.current = load;
    void load().catch(() => {});
    return () => {
      active = false;
    };
  }, [change, revision, attempt, chatRevision, chats, scope]);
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
          const latest = await loadLatest.current?.(isCurrentVisit);
          const fresh = latest ?? state;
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
