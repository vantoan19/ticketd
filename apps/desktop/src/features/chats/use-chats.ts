import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useReducer,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { useChatClient, type ChatSnapshot } from "@/features/chats/client";
import { applyChange, reopened } from "@/features/chats/model";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";

export * from "@/features/chats/chat-contexts";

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
    let frame: number | null = null;
    let dirty = false;

    const cancelFrame = () => {
      if (frame !== null) {
        window.cancelAnimationFrame(frame);
        frame = null;
      }
      dirty = false;
    };

    const onFrame = () => {
      frame = null;
      if (dirty && drawn.current) {
        dirty = false;
        draw();
        frame = window.requestAnimationFrame(onFrame);
      } else {
        dirty = false;
      }
    };

    const scheduleTextDraw = () => {
      if (!drawn.current) return;
      if (frame === null) {
        draw();
        if (typeof window.requestAnimationFrame === "function") {
          frame = window.requestAnimationFrame(onFrame);
        }
      } else {
        dirty = true;
      }
    };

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
          cancelFrame();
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
                cancelFrame();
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
              if (change.kind === "text") {
                scheduleTextDraw();
              } else {
                cancelFrame();
                if (drawn.current) draw();
              }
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
      cancelFrame();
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
