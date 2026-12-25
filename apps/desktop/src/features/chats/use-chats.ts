import {
  createContext,
  use,
  useCallback,
  useContext,
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useReducer,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import {
  unavailableChatClient,
  useChatClient,
  type AttentionChats,
  type ChatOverview,
  type ChatSnapshot,
  type ChatSummary,
  type LinkRef,
  type OpenRequest,
  type Retention,
} from "@/features/chats/client";
import { applyChange, keepUnchanged, reopened } from "@/features/chats/model";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useVisible } from "@/lib/workspace-reads";
import type { ChatRequest } from "@/features/chats/ticket-chat";

export type ChatFeature = {
  overview: ChatOverview;
  /** Rises whenever any Chat's summary may have changed. */
  revision: number;
  /** Changes when the Workspace is replaced, invalidating saved Chat reads. */
  workspaceGeneration?: number;
  /** The last clicked Chat notification; `n` rises with each click. */
  openRequest: { request: OpenRequest; n: number } | null;
  /** The last Chat asked for from another view; `n` rises with each request. */
  chatRequest: { request: ChatRequest; n: number } | null;
  /** Shows a Chat or starts New Chat on the Chats screen. */
  requestChat: (request: ChatRequest) => void;
  replaceWorkspace?: () => void;
};

export const NO_CHAT_OVERVIEW: ChatOverview = {
  needs_you: 0,
  unread: 0,
  app_icon: 0,
  working: 0,
};

export const ChatFeatureContext = createContext<ChatFeature>({
  overview: NO_CHAT_OVERVIEW,
  revision: 0,
  openRequest: null,
  chatRequest: null,
  requestChat: () => {},
});
export const useChatFeature = () => useContext(ChatFeatureContext);

/** What another view, or a notification, asked the Chats screen for. Apart from the overview, so the app is not drawn again whenever a Chat changes. */
export type ChatRequests = Pick<
  ChatFeature,
  | "openRequest"
  | "chatRequest"
  | "requestChat"
  | "replaceWorkspace"
  | "workspaceGeneration"
>;
export const ChatRequestsContext = createContext<ChatRequests | null>(null);
/** Reads the whole Chat context only where nothing gives the requests alone. */
export const useChatRequests = (): ChatRequests =>
  use(ChatRequestsContext) ?? use(ChatFeatureContext);

/** The counts alone: they change far less often than the Chats do. */
export const ChatOverviewContext = createContext<ChatOverview | null>(null);
/** Reads the whole Chat context only where nothing gives the counts alone. */
export const useChatOverview = (): ChatOverview =>
  use(ChatOverviewContext) ?? use(ChatFeatureContext).overview;

/** The agents at work on each ticket, for lists of tickets. */
export const TicketAgentDigestContext = createContext<
  ChatOverview["ticket_agents"] | undefined
>(undefined);

/** The current Workspace's Active and Archived summaries, also read by Inbox. */
export const ChatSummaryListContext = createContext<{
  summaries: AttentionChats | null;
  error: FailureDescription | null;
  retry: () => void;
} | null>(null);

export function useChatList(scope: Retention, active: boolean) {
  const client = useChatClient();
  const shared = useContext(ChatSummaryListContext);
  const visible = useVisible();
  // Trash and standalone Chat views have their own scope read.
  const readScope =
    (scope === "trashed" || shared === null) && active && visible;
  const revision = readScope ? use(ChatFeatureContext).revision : 0;
  const [state, setState] = useState<{
    scope: Retention;
    chats: ChatSummary[];
    known: boolean;
    error: FailureDescription | null;
  } | null>(null);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    if (!readScope) return;
    let current = true;
    client.listChats(scope).then(
      (chats) =>
        current &&
        setState((previous) =>
          keepUnchanged(previous, { scope, chats, known: true, error: null }),
        ),
      (reason: unknown) =>
        current &&
        setState((previous) => ({
          scope,
          chats: previous?.scope === scope ? previous.chats : [],
          known: previous?.scope === scope && previous.known,
          error: describeFailure(reason, "load Chats"),
        })),
    );
    return () => {
      current = false;
    };
  }, [client, scope, revision, attempt, readScope]);
  if (scope !== "trashed" && shared) {
    if (!shared.summaries && !shared.error) return null;
    return {
      chats: shared.summaries?.[scope] ?? [],
      known: shared.summaries !== null,
      error: shared.error,
      retry: shared.retry,
    };
  }
  // Another scope's rows are never shown under this scope's title.
  const list = state?.scope === scope ? state : null;
  return list && { ...list, retry: () => setAttempt((count) => count + 1) };
}

/**
 * The Chats linked to one record, kept current: refetched whenever the host
 * says any summary changed. `retry` asks again after a failure.
 */
export function useLinkedChats(link: LinkRef | null) {
  const client = useChatClient();
  const { revision } = useChatFeature();
  const [attempt, setAttempt] = useState(0);
  const key = link ? `${link.kind}:${link.id}` : "";
  const [state, setState] = useState<{
    key: string;
    chats: ChatSummary[];
    error: FailureDescription | null;
  } | null>(null);
  // A view mounted without a Chat client (such as an isolated Ticket surface) resolves empty like `inbox-attention.tsx`.
  const linkedChats = useEffectEvent(() =>
    link
      ? client === unavailableChatClient
        ? Promise.resolve<ChatSummary[]>([])
        : client.linkedTo(link)
      : null,
  );
  useEffect(() => {
    const asked = linkedChats();
    if (!asked) return;
    let current = true;
    asked.then(
      (chats) =>
        current &&
        setState((last) => keepUnchanged(last, { key, chats, error: null })),
      (reason: unknown) =>
        current &&
        setState({
          key,
          chats: [],
          error: describeFailure(reason, "load Chats"),
        }),
    );
    return () => {
      current = false;
    };
  }, [client, key, revision, attempt]);
  return {
    list: state?.key === key ? state : null,
    retry: () => setAttempt((count) => count + 1),
  };
}

export type ChatHistoryRead = {
  loading: boolean;
  error?: FailureDescription;
};

/** A Chat's latest snapshot, for `useChat` to read as it draws. */
function latestSnapshot() {
  let snapshot: ChatSnapshot | null = null;
  return {
    read: () => snapshot,
    write: (next: ChatSnapshot) => {
      snapshot = next;
    },
    /** `useChat` asks for its own renders. */
    quiet: () => () => {},
  };
}

/**
 * One open Chat: a snapshot, then the ordered changes after it. A gap or a
 * resync marker reopens the Chat for a fresh snapshot rather than patching
 * over what was missed; the host stays the owner of the work throughout.
 */
export function useChat(id: string, shown = true) {
  const client = useChatClient();
  // A hidden Chat follows its work without being drawn, and shows the latest of
  // it in its first frame.
  const [feed] = useState(latestSnapshot);
  const [, draw] = useReducer((count: number) => count + 1, 0);
  const snapshot = useSyncExternalStore(feed.quiet, feed.read);
  const drawn = useRef(shown);
  useLayoutEffect(() => {
    drawn.current = shown;
  }, [shown]);
  const [error, setError] = useState<FailureDescription | null>(null);
  const [history, setHistory] = useState<
    (ChatHistoryRead & { id: string }) | null
  >(null);
  const commands = useRef<{
    loadEarlier: () => void;
    retry: () => void;
  } | null>(null);
  useEffect(() => {
    let pending: AbortController | undefined;
    let stopFeed: (() => void) | undefined;
    let feedSignal: AbortSignal | undefined;
    let latest: ChatSnapshot | undefined;
    let page: AbortController | undefined;
    let waitingForPage = false;

    function open() {
      const request = new AbortController();
      const { signal } = request;
      pending = request;
      // Reopen the whole visible window after a gap or failed attach.
      const history = latest ? { start: latest.history_start ?? 0 } : undefined;
      client.openChat(id, signal, history).then(
        (opened) => {
          if (signal.aborted) return;
          pending = undefined;
          stopFeed?.();
          latest = latest ? reopened(latest, opened) : opened;
          feed.write(latest);
          if (drawn.current) draw();
          setError(null);
          waitingForPage = false;
          // A reconnect may finish after a failed page. Keep its Retry visible,
          // and keep the same object when unchanged so a hidden Chat does not redraw.
          setHistory((current) => {
            if (opened.earlier && current?.id === id && current.error)
              return current;
            const loading = page !== undefined;
            if (
              current?.id === id &&
              current.loading === loading &&
              current.error === undefined
            )
              return current;
            return { id, loading };
          });

          let unsubscribe: (() => void) | undefined;
          const stop = () => {
            request.abort();
            unsubscribe?.();
            unsubscribe = undefined;
          };
          stopFeed = stop;
          feedSignal = signal;
          unsubscribe = client.subscribe(
            id,
            opened.cursor,
            (change) => {
              if (signal.aborted || !latest) return;
              const next = applyChange(latest, change);
              if (next === "resync") {
                stopFeed = undefined;
                feedSignal = undefined;
                stop();
                if (!pending) open();
                return;
              }
              if (change.kind === "history" && next !== latest) {
                waitingForPage = false;
                if (!page)
                  setHistory((current) =>
                    current?.id === id &&
                    !current.loading &&
                    current.error === undefined
                      ? current
                      : { id, loading: false },
                  );
              }
              latest = next;
              feed.write(next);
              if (drawn.current) draw();
            },
            signal,
          );
          // Subscribe can replay a resync before returning its cleanup.
          if (signal.aborted) stop();
        },
        (reason: unknown) => {
          if (signal.aborted) return;
          pending = undefined;
          request.abort();
          setError(describeFailure(reason, "open this Chat"));
        },
      );
    }

    open();
    commands.current = {
      loadEarlier() {
        if (
          pending ||
          page ||
          waitingForPage ||
          !latest?.earlier ||
          latest.history_start == null ||
          !feedSignal
        )
          return;
        const request = new AbortController();
        page = request;
        waitingForPage = true;
        setHistory({ id, loading: true });
        function settled() {
          page = undefined;
          if (!stopFeed && !pending) open();
        }
        client.loadEarlier(id, latest.history_start, feedSignal).then(
          () => {
            if (request.signal.aborted) return;
            settled();
            if (stopFeed && !waitingForPage) setHistory({ id, loading: false });
          },
          (reason: unknown) => {
            if (request.signal.aborted) return;
            waitingForPage = false;
            setHistory({
              id,
              loading: false,
              error: describeFailure(reason, "load earlier messages"),
            });
            settled();
          },
        );
      },
      retry() {
        if (!pending && !page) open();
      },
    };
    return () => {
      commands.current = null;
      page?.abort();
      pending?.abort();
      stopFeed?.();
    };
  }, [client, id, feed]);
  const loadEarlier = useCallback(() => commands.current?.loadEarlier(), []);
  return {
    snapshot: snapshot?.chat.id === id ? snapshot : null,
    error,
    retry: () => commands.current?.retry(),
    history: history?.id === id ? history : null,
    loadEarlier,
  };
}
