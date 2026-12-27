import { useEffect, useMemo, useRef } from "react";
import { useInfiniteQuery } from "@tanstack/react-query";
import { readKey, skip, words, type PagedReadSpec, type Skip } from "./catalog";
import {
  statusOf,
  useFailure,
  useKeepPreviousPlaceholder,
  useLatest,
  withCurrent,
  type ReadOptions,
  type ReadState,
} from "./read-state";
import { useReads } from "./reads-context";
import { useVisible } from "./visibility-context";

export type PagedState<V> = ReadState<V> & {
  /** Whether there is another page to show. */
  more: boolean;
  /** Reads one more page; ignored while one is loading. */
  showMore(): void;
  /** Re-reads the loaded pages, before any pending request for the next page. */
  refresh(): void;
  loadingMore: boolean;
  /** Whether `failure` is a failed `showMore()`, not a failed read or re-read. */
  failedMore: boolean;
};

/**
 * A read in pages. `showMore()` reads one more page. A change re-reads every
 * page loaded so far, in order, and never collapses what the person expanded.
 * Failure and visibility work as for `useRead`; a failed `showMore()` keeps the
 * loaded pages and words its failure with the read's `more` action.
 */
export function usePagedRead<A, V, P>(
  spec: PagedReadSpec<A, V, P>,
  args: A | Skip,
  { active = true, defer = false, keepPreviousData = false }: ReadOptions = {},
): PagedState<V> {
  const reads = useReads("usePagedRead");
  const visible = useVisible();
  const skipped = args === skip;
  const enabled = !skipped && visible && active;
  // The key as a value that changes only when the read's identity does.
  const identity = JSON.stringify(readKey(spec, args));
  const queryKey = useMemo(() => JSON.parse(identity) as unknown[], [identity]);
  const lastReady = useRef<string | null>(null);
  const placeholderData = useKeepPreviousPlaceholder(
    reads,
    spec,
    queryKey,
    lastReady,
    skipped,
    keepPreviousData,
  );
  const query = useInfiniteQuery(
    {
      queryKey,
      queryFn: ({ pageParam }) =>
        reads.gate(() => spec.call(args as A, pageParam)),
      initialPageParam: 0,
      getNextPageParam: (last, all) => spec.next(last, all) ?? undefined,
      enabled: (entry) => enabled && reads.mayRead(entry),
      placeholderData,
      meta: { visible: enabled, defer },
    },
    reads.client,
  );
  useEffect(() => {
    if (skipped) lastReady.current = null;
    else if (query.data !== undefined && !query.isPlaceholderData)
      lastReady.current = identity;
  });
  const action = skipped
    ? ""
    : words(query.isFetchNextPageError ? spec.more : spec.failure, args as A);
  const { failure, more: failedMore } = useFailure(
    query,
    identity,
    action,
    query.isFetchNextPageError,
  );
  const data = skipped ? undefined : query.data;
  const value = useMemo(
    () => (data === undefined ? undefined : spec.join(data.pages)),
    [data, spec],
  );
  const refetch = query.refetch;
  const loadingMore = !skipped && query.isFetchingNextPage;
  // The buttons may be from an earlier render, so they act on the latest one.
  // The engine reads the page when the pages before it are current, so a click
  // during a re-read is not lost; see `Reads.showMore`.
  const showMore = useLatest(() => {
    if (enabled && !query.isPlaceholderData) reads.showMore(queryKey);
  });
  const refresh = useLatest(() => {
    if (enabled && !query.isPlaceholderData) reads.refreshPages(queryKey);
  });
  // Retry repeats what failed: the page after a failed "Show more", the loaded
  // pages after a failed re-read. It resolves once that read has answered.
  const retry = useLatest(async () => {
    if (!enabled) return;
    await reads.reread(queryKey, () =>
      failedMore ? reads.showMore(queryKey, true) : refetch(),
    );
  });
  // A page asked for while hidden is read when the view is shown again, and is
  // forgotten when the last view of the read goes away.
  useEffect(() => {
    if (!enabled) return;
    if (!defer) reads.resume(queryKey);
    reads.resumeMore(queryKey);
  }, [reads, enabled, defer, queryKey]);
  useEffect(() => {
    if (!skipped) return reads.watchMore(queryKey);
  }, [reads, skipped, queryKey]);
  return withCurrent(
    {
      value,
      failure: skipped ? null : failure,
      failedMore: skipped ? false : failedMore,
      retry,
      status: skipped
        ? "idle"
        : statusOf(
            value !== undefined,
            failure !== null,
            enabled,
            query.isPlaceholderData,
          ),
      more: !skipped && !query.isPlaceholderData && query.hasNextPage,
      showMore,
      refresh,
      loadingMore,
    },
    // A failed re-read leaves the pages as old as the change that asked for it;
    // a failed "Show more" leaves them as current as they were read.
    () =>
      !skipped &&
      query.data !== undefined &&
      !query.isPlaceholderData &&
      !query.isStale &&
      !(query.isRefetchError && !query.isFetchNextPageError),
  );
}
