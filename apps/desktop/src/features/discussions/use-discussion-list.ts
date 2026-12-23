/** One source's discussions: loading them, paging them and writing to them. */
import { useCallback, useEffect, useRef, useState } from "react";
import {
  discussions,
  type Discussion,
  type DiscussionPage,
} from "@/lib/api/discussions";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { useVisible } from "@/lib/workspace-reads/visibility-context";

export function useDiscussionList({
  sourceId,
  load,
  reloadKey = "",
  beforeWrite,
  onScreen,
}: {
  /** Null while there is nothing to discuss. */
  sourceId: string | null;
  load: (
    sourceId: string,
    includeResolved: boolean,
    offset?: number,
  ) => Promise<DiscussionPage>;
  /** Changes when the source does, so pins are looked for again. */
  reloadKey?: string;
  /** Saves what is on screen, so a write sees the same source. */
  beforeWrite?: () => Promise<void>;
  /** Whether the threads are being shown: an answer in one is then read. */
  onScreen: boolean;
}) {
  const changes = useWorkspaceChange();
  const [resolved, setResolved] = useState(false);
  const [items, setItems] = useState<Discussion[]>([]);
  const [next, setNext] = useState<number | null>(null);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [version, setVersion] = useState(0);
  const request = useRef<{ key: string; id: string } | null>(null);
  const [loaded, setLoaded] = useState(false);
  const reload = useCallback(() => setVersion((value) => value + 1), []);
  const [shownSource, setShownSource] = useState(sourceId);
  if (shownSource !== sourceId) {
    setShownSource(sourceId);
    setItems([]);
    setNext(null);
    setFailure(null);
    setLoaded(false);
  }

  useEffect(() => {
    if (!sourceId) return;
    let stale = false;
    load(sourceId, resolved).then(
      (page) => {
        if (stale) return;
        setItems(page.discussions);
        setNext(page.next_offset);
        setFailure(null);
        setLoaded(true);
      },
      (reason: unknown) => {
        if (!stale) setFailure(describeFailure(reason, "load the comments"));
      },
    );
    return () => {
      stale = true;
    };
  }, [sourceId, load, resolved, reloadKey, changes, version]);

  // An answer on screen here is read in the discussion's Chat too.
  const shown = useVisible() && onScreen;
  useEffect(() => {
    if (!shown || items.length === 0) return;
    // A failure leaves the Chat unread, where it can still be read.
    discussions.seen(items.map((item) => item.id)).catch(() => {});
  }, [shown, items]);

  /** Runs one write. A retry of the same words reuses its request ID. */
  const write = async (
    key: string,
    action: string,
    run: (requestId: string) => Promise<unknown>,
  ) => {
    if (request.current?.key !== key)
      request.current = { key, id: crypto.randomUUID() };
    try {
      await beforeWrite?.();
      await run(request.current.id);
      request.current = null;
      setFailure(null);
      reload();
      return true;
    } catch (reason) {
      setFailure(describeFailure(reason, action, { readable: true }));
      // A send can be saved and then fail to start; show where it stands.
      reload();
      return false;
    }
  };

  const loadMore = async () => {
    if (!sourceId || next === null) return;
    try {
      const page = await load(sourceId, resolved, next);
      setItems((current) => [...current, ...page.discussions]);
      setNext(page.next_offset);
    } catch (reason) {
      setFailure(describeFailure(reason, "load the comments"));
    }
  };

  const unresolved = items.filter((item) => !item.resolved_at).length;
  return {
    loaded,
    items,
    next,
    failure,
    resolved,
    setResolved,
    reload,
    reloadKey: `${changes}:${version}`,
    write,
    loadMore,
    unresolved,
    count: next === null ? String(unresolved) : `${unresolved}+`,
  };
}
