/** One source's discussions: loading them, paging them and writing to them. */
import { useCallback, useEffect, useRef, useState } from "react";
import { type Discussion, type DiscussionPage } from "@/lib/api/discussions";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { returned } from "./return-to";

export function useDiscussionList({
  sourceId,
  load,
  reloadKey = "",
  beforeWrite,
  returning = null,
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
  /** The discussion the person is coming back to, which may be on a later page. */
  returning?: string | null;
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
  /** Whether the last list read, or failed to, held resolved discussions too. */
  const [readAll, setReadAll] = useState(false);
  const reload = useCallback(() => setVersion((value) => value + 1), []);
  const [shownSource, setShownSource] = useState(sourceId);
  if (shownSource !== sourceId) {
    setShownSource(sourceId);
    setItems([]);
    setNext(null);
    setLoadFailure(null);
    setWriteFailure(null);
    setLoaded(false);
    setReadAll(false);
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
        setReadAll(resolved);
      },
      (reason: unknown) => {
        if (stale) return;
        setLoadFailure(describeFailure(reason, "load the comments"));
        setReadAll(resolved);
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

  // One page at a time, and never into the list of another source.
  const listed = `${sourceId}:${resolved}`;
  const shownList = useRef(listed);
  const paging = useRef<string | null>(null);
  useEffect(() => {
    shownList.current = listed;
  }, [listed]);
  const loadMore = useCallback((): void => {
    if (!sourceId || next === null || paging.current === listed) return;
    paging.current = listed;
    const current = () => shownList.current === listed;
    load(sourceId, resolved, next)
      .then(
        (page) => {
          if (!current()) return;
          setItems((items) => [
            ...items,
            ...page.discussions.filter(
              (item) => !items.some((shown) => shown.id === item.id),
            ),
          ]);
          setNext(page.next_offset);
          setLoadFailure(null);
        },
        (reason: unknown) => {
          if (current())
            setLoadFailure(describeFailure(reason, "load the comments"));
        },
      )
      .finally(() => {
        if (paging.current === listed) paging.current = null;
      });
  }, [sourceId, next, listed, load, resolved]);

  // Looks for it page by page. One that is not there must not hold the panel open.
  const missing =
    returning !== null &&
    resolved &&
    readAll &&
    !items.some((item) => item.id === returning);
  useEffect(() => {
    if (!missing) return;
    if (next !== null && !loadFailure) loadMore();
    else returned();
  }, [missing, next, loadFailure, loadMore]);

  /** The person's own choice of what is listed ends the search too. */
  const chooseResolved = (next: boolean) => {
    if (returning !== null && !next) returned();
    setResolved(next);
  };

  const unresolved = items.filter((item) => !item.resolved_at).length;
  return {
    loaded,
    items,
    next,
    failure: writeFailure ?? loadFailure,
    resolved,
    setResolved: chooseResolved,
    reload,
    reloadKey: `${changes}:${version}`,
    write,
    loadMore,
    unresolved,
    count: next === null ? String(unresolved) : `${unresolved}+`,
  };
}
