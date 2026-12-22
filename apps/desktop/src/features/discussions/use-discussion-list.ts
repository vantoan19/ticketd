/** A page-by-page list of one source's discussions, and writes that retry safely. */
import { useCallback, useEffect, useRef, useState } from "react";
import type { Discussion, DiscussionPage } from "@/lib/api/discussions";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWorkspaceChange } from "@/lib/workspace-change";

export function useDiscussionList(
  /** Null while there is no source to read. */
  sourceId: string | null,
  includeResolved: boolean,
  load: (
    sourceId: string,
    includeResolved: boolean,
    offset: number,
  ) => Promise<DiscussionPage>,
) {
  const changes = useWorkspaceChange();
  const [items, setItems] = useState<Discussion[]>([]);
  const [next, setNext] = useState<number | null>(null);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [version, setVersion] = useState(0);
  const request = useRef<{ key: string; id: string } | null>(null);
  const reload = useCallback(() => setVersion((value) => value + 1), []);

  useEffect(() => {
    if (!sourceId) return;
    let stale = false;
    load(sourceId, includeResolved, 0).then(
      (page) => {
        if (stale) return;
        setItems(page.discussions);
        setNext(page.next_offset);
        setFailure(null);
      },
      (reason: unknown) => {
        if (!stale) setFailure(describeFailure(reason, "load the comments"));
      },
    );
    return () => {
      stale = true;
    };
  }, [sourceId, includeResolved, load, changes, version]);

  const loadMore = async () => {
    if (!sourceId || next === null) return;
    try {
      const page = await load(sourceId, includeResolved, next);
      setItems((current) => [...current, ...page.discussions]);
      setNext(page.next_offset);
    } catch (reason) {
      setFailure(describeFailure(reason, "load the comments"));
    }
  };

  /** Runs one write. A retry of the same words reuses its request ID. */
  const write = async (
    key: string,
    action: string,
    run: (requestId: string) => Promise<unknown>,
  ) => {
    if (request.current?.key !== key)
      request.current = { key, id: crypto.randomUUID() };
    try {
      await run(request.current.id);
      request.current = null;
      setFailure(null);
      reload();
      return true;
    } catch (reason) {
      setFailure(describeFailure(reason, action, { readable: true }));
      return false;
    }
  };

  const unresolved = sourceId
    ? items.filter((item) => !item.resolved_at).length
    : 0;
  return {
    items: sourceId ? items : [],
    next: sourceId ? next : null,
    unresolved,
    failure,
    reload,
    loadMore,
    write,
    reloadKey: `${changes}:${version}`,
  };
}
