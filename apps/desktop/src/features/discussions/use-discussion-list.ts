/** One source's discussions: loading them, paging them and writing to them. */
import { useCallback, useEffect, useRef, useState } from "react";
import { type Discussion, type DiscussionPage } from "@/lib/api/discussions";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWorkspaceChange } from "@/lib/workspace-change";

export function useDiscussionList({
  sourceId,
  load,
  reloadKey = "",
  beforeWrite,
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
}) {
  const changes = useWorkspaceChange();
  const [resolved, setResolved] = useState(false);
  const [items, setItems] = useState<Discussion[]>([]);
  const [next, setNext] = useState<number | null>(null);
  const [loadFailure, setLoadFailure] = useState<FailureDescription | null>(
    null,
  );
  // Kept apart: the reload after a failed write must not take its message away.
  const [writeFailure, setWriteFailure] = useState<FailureDescription | null>(
    null,
  );
  const [version, setVersion] = useState(0);
  const request = useRef<{ key: string; id: string } | null>(null);
  const [loaded, setLoaded] = useState(false);
  const reload = useCallback(() => setVersion((value) => value + 1), []);
  const [shownSource, setShownSource] = useState(sourceId);
  if (shownSource !== sourceId) {
    setShownSource(sourceId);
    setItems([]);
    setNext(null);
    setLoadFailure(null);
    setWriteFailure(null);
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
        setLoadFailure(null);
        setLoaded(true);
      },
      (reason: unknown) => {
        if (!stale)
          setLoadFailure(describeFailure(reason, "load the comments"));
      },
    );
    return () => {
      stale = true;
    };
  }, [sourceId, load, resolved, reloadKey, changes, version]);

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
      setWriteFailure(null);
      reload();
      return true;
    } catch (reason) {
      setWriteFailure(describeFailure(reason, action, { readable: true }));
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
      setLoadFailure(describeFailure(reason, "load the comments"));
    }
  };

  const unresolved = items.filter((item) => !item.resolved_at).length;
  return {
    loaded,
    items,
    next,
    failure: writeFailure ?? loadFailure,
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
