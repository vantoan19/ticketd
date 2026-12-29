import {
  createContext,
  use,
  useContext,
  useEffect,
  useEffectEvent,
  useMemo,
  useState,
} from "react";
import {
  unavailableChatClient,
  useChatClient,
} from "@/features/chats/client-core";
import type {
  AttentionChats,
  ChatOverview,
  ChatSummary,
  LinkRef,
  OpenRequest,
  Retention,
} from "@/features/chats/client";
import type { TicketAgent } from "@/features/chats/ticket-agents";
import type { ChatRequest } from "@/features/chats/ticket-chat";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { keepUnchanged, useVisible } from "@/lib/workspace-reads";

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

/** One host projection for the ticket-scanning views. Null until the host supplies one. */
export function useTicketAgentDigest(): ReadonlyMap<
  string,
  TicketAgent[]
> | null {
  const shared = use(TicketAgentDigestContext);
  // Reads the whole Chat context only where nothing gives the digest alone.
  const agents =
    shared === undefined
      ? use(ChatFeatureContext).overview.ticket_agents
      : shared;
  return useMemo(() => (agents ? new Map(agents) : null), [agents]);
}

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
