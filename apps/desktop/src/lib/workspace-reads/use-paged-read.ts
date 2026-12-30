import {
  useCallback,
  useEffect,
  useInsertionEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import {
  InfiniteQueryObserver,
  notifyManager,
  type InfiniteData,
  type InfiniteQueryObserverResult,
  type QueryKey,
} from "@tanstack/react-query";
import { describeFailure } from "@/lib/api/describe-failure";
import { readKey, skip, words, type PagedReadSpec, type Skip } from "./catalog";
import type { Reads } from "./engine";
import {
  keptFailure,
  previousPlaceholder,
  statusOf,
  withCurrent,
  type Kept,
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
  options?: ReadOptions,
): PagedState<V> {
  return usePagedReads(spec, [["", args]], options)[0]!;
}

type Observer<P> = InfiniteQueryObserver<
  P,
  Error,
  InfiniteData<P>,
  QueryKey,
  number
>;
type Result<P> = InfiniteQueryObserverResult<InfiniteData<P>, Error>;

/** What one entry keeps between renders. */
type Entry<A, V, P> = {
  observer?: Observer<P>;
  lastReady: { current: string | null };
  kept: Kept | null;
  argsSpec?: PagedReadSpec<A, V, P> | undefined;
  argsPrimitive?: A | Skip | undefined;
  identity?: string;
  queryKey?: unknown[];
  placeholderFor?: string;
  placeholder?: ReturnType<typeof previousPlaceholder> | undefined;
  optionsReads?: Reads;
  optionsSpec?: PagedReadSpec<A, V, P>;
  optionsIdentity?: string;
  optionsEnabled?: boolean;
  optionsDefer?: boolean;
  optionsPlaceholder?: ReturnType<typeof previousPlaceholder> | undefined;
  options?: Parameters<Observer<P>["setOptions"]>[0] & {
    _optimisticResults: "optimistic";
  };
  described?: {
    error: unknown;
    action: string;
    failure: ReadState<V>["failure"];
  };
  joined?: { data: InfiniteData<P>; value: V };
  /** The last render's view of the read, for the stable functions below. */
  now?: {
    reads: Reads;
    queryKey: QueryKey;
    enabled: boolean;
    result: Result<P>;
    failedMore: boolean;
  };
  showMore(): void;
  refresh(): void;
  retry(): Promise<void>;
};

function newEntry<A, V, P>(): Entry<A, V, P> {
  const entry: Entry<A, V, P> = {
    lastReady: { current: null },
    kept: null,
    // The buttons may be from an earlier render, so they act on the latest one.
    // The engine reads the page when the pages before it are current, so a click
    // during a re-read is not lost; see `Reads.showMore`.
    showMore() {
      const now = entry.now;
      if (now?.enabled && !now.result.isPlaceholderData)
        now.reads.showMore(now.queryKey);
    },
    refresh() {
      const now = entry.now;
      if (now?.enabled && !now.result.isPlaceholderData)
        now.reads.refreshPages(now.queryKey);
    },
    // Retry repeats what failed: the page after a failed "Show more", the loaded
    // pages after a failed re-read. It resolves once that read has answered.
    async retry() {
      const now = entry.now;
      if (!now?.enabled) return;
      await now.reads.reread(now.queryKey, () =>
        now.failedMore
          ? now.reads.showMore(now.queryKey, true)
          : now.result.refetch(),
      );
    },
  };
  return entry;
}

/** The last array it was given, while the next one holds the same things. */
function sameUntilChanged() {
  let seen: unknown[] = [];
  return (next: unknown[]) => {
    if (
      next.length !== seen.length ||
      next.some((item, index) => item !== seen[index])
    )
      seen = next;
    return seen;
  };
}

/** What a later placeholder may keep: the arguments last read with an answer. */
function settle(
  entry: { lastReady: { current: string | null } },
  identity: string | null,
) {
  entry.lastReady.current = identity;
}

/**
 * `usePagedRead` for a list of any length: each `[id, args]` is a read of its
 * own, with its own pages, failure and retry. An ID keeps its entry, and so its
 * previous value, while its arguments change.
 */
export function usePagedReads<A, V, P>(
  spec: PagedReadSpec<A, V, P>,
  list: ReadonlyArray<readonly [id: string, args: A | Skip]>,
  { active = true, defer = false, keepPreviousData = false }: ReadOptions = {},
): PagedState<V>[] {
  const reads = useReads("usePagedRead");
  const visible = useVisible();
  const [entries] = useState(() => new Map<string, Entry<A, V, P>>());

  const rendered = list.map(([id, args]) => {
    let entry = entries.get(id);
    if (!entry) entries.set(id, (entry = newEntry()));
    const skipped = args === skip;
    const enabled = !skipped && visible && active;
    // The key as text that changes only when the read's identity does.
    const isPrimitive =
      args === undefined ||
      args === null ||
      args === skip ||
      typeof args !== "object";
    let identity: string;
    if (
      isPrimitive &&
      entry.argsSpec === spec &&
      Object.is(entry.argsPrimitive, args) &&
      entry.identity !== undefined
    ) {
      identity = entry.identity;
    } else {
      const rawKey = readKey(spec, args);
      identity = JSON.stringify(rawKey);
      if (entry.identity !== identity) {
        entry.identity = identity;
        entry.queryKey = isPrimitive
          ? (rawKey as unknown[])
          : (JSON.parse(identity) as unknown[]);
      }
      entry.argsSpec = isPrimitive ? spec : undefined;
      entry.argsPrimitive = isPrimitive ? args : undefined;
    }
    const queryKey = entry.queryKey!;
    const placeholderFor = `${identity}${skipped}${keepPreviousData}`;
    if (entry.placeholderFor !== placeholderFor) {
      entry.placeholderFor = placeholderFor;
      entry.placeholder = previousPlaceholder(
        reads,
        spec,
        queryKey,
        entry.lastReady,
        skipped,
        keepPreviousData,
      );
    }
    if (
      !entry.options ||
      entry.optionsReads !== reads ||
      entry.optionsSpec !== spec ||
      entry.optionsIdentity !== identity ||
      entry.optionsEnabled !== enabled ||
      entry.optionsDefer !== defer ||
      entry.optionsPlaceholder !== entry.placeholder
    ) {
      entry.optionsReads = reads;
      entry.optionsSpec = spec;
      entry.optionsIdentity = identity;
      entry.optionsEnabled = enabled;
      entry.optionsDefer = defer;
      entry.optionsPlaceholder = entry.placeholder;
      const nextOptions = reads.client.defaultQueryOptions({
        queryKey,
        queryFn: ({ pageParam }: { pageParam: unknown }) =>
          reads.gate(() => spec.call(args as A, pageParam as number)),
        initialPageParam: 0,
        getNextPageParam: (last: P, all: P[]) =>
          spec.next(last, all) ?? undefined,
        enabled: (query: Parameters<Reads["mayRead"]>[0]) =>
          enabled && reads.mayRead(query),
        placeholderData: entry.placeholder,
        meta: { visible: enabled, defer },
      } as never) as unknown as Parameters<Observer<P>["setOptions"]>[0] & {
        _optimisticResults: "optimistic";
      };
      nextOptions._optimisticResults = "optimistic";
      entry.options = nextOptions;
    }
    const options = entry.options;
    const observer = (entry.observer ??= new InfiniteQueryObserver(
      reads.client,
      options as never,
    ) as unknown as Observer<P>);
    const optimistic = observer.getOptimisticResult(options as never);
    return {
      id,
      args,
      entry,
      observer,
      options,
      skipped,
      enabled,
      identity,
      queryKey,
      optimistic: optimistic as Result<P>,
    };
  });

  const latestRendered = useRef(rendered);
  useInsertionEffect(() => {
    latestRendered.current = rendered;
  });

  // One subscription for the whole list, renewed when its IDs change.
  const idsKey =
    list.length === 0 ? "" : `\x01${list.map(([id]) => id).join("\0")}`;
  const subscribe = useCallback(
    (changed: () => void) => {
      if (!idsKey) return () => {};
      const notify = notifyManager.batchCalls(changed);
      const observers = latestRendered.current.map((read) => read.observer);
      const stop = observers.map((observer) => observer.subscribe(notify));
      // An answer between the render and here is not lost.
      for (const observer of observers) observer.updateResult();
      return () => stop.forEach((unsubscribe) => unsubscribe());
    },
    [idsKey],
  );
  const [results] = useState(() => sameUntilChanged());
  const snapshot = () =>
    results(rendered.map((read) => read.observer.getCurrentResult()));
  useSyncExternalStore(subscribe, snapshot, snapshot);
  const appliedOptionsRef = useRef<WeakMap<Observer<P>, unknown>>(
    new WeakMap(),
  );
  useEffect(() => {
    const applied = appliedOptionsRef.current;
    for (const { observer, options } of rendered) {
      if (applied.get(observer) !== options) {
        applied.set(observer, options);
        observer.setOptions(options as never);
      }
    }
  });

  const states = rendered.map((read) => {
    const { entry, args, skipped, enabled, identity, queryKey } = read;
    // Properties are tracked: a view re-renders only for the ones it reads.
    const query = read.observer.trackResult(
      read.optimistic as never,
    ) as unknown as Result<P>;
    const action = skipped
      ? ""
      : words(query.isFetchNextPageError ? spec.more : spec.failure, args as A);
    entry.kept = keptFailure(
      entry.kept,
      query,
      identity,
      action,
      query.isFetchNextPageError,
    );
    const error = entry.kept?.error ?? null;
    const worded = entry.kept?.action ?? "";
    if (entry.described?.error !== error || entry.described.action !== worded)
      entry.described = {
        error,
        action: worded,
        failure: error === null ? null : describeFailure(error, worded),
      };
    const failure = entry.described.failure;
    const failedMore = entry.kept?.more ?? false;
    const data = skipped ? undefined : query.data;
    if (data !== undefined && entry.joined?.data !== data)
      entry.joined = { data, value: spec.join(data.pages) };
    const value = data === undefined ? undefined : entry.joined!.value;
    entry.now = {
      reads,
      queryKey,
      enabled,
      result: query,
      failedMore,
    };
    return withCurrent(
      {
        value,
        failure: skipped ? null : failure,
        failedMore: skipped ? false : failedMore,
        retry: entry.retry,
        status: skipped
          ? ("idle" as const)
          : statusOf(
              value !== undefined,
              failure !== null,
              enabled,
              query.isPlaceholderData,
            ),
        more: !skipped && !query.isPlaceholderData && query.hasNextPage,
        showMore: entry.showMore,
        refresh: entry.refresh,
        loadingMore: !skipped && query.isFetchingNextPage,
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
  });

  useEffect(() => {
    for (const { entry, skipped, identity, optimistic } of rendered) {
      if (skipped) settle(entry, null);
      else if (optimistic.data !== undefined && !optimistic.isPlaceholderData)
        settle(entry, identity);
    }
  });
  // A page asked for while hidden is read when the view is shown again, and is
  // forgotten when the last view of the read goes away.
  const shownKey = rendered.some((read) => read.enabled)
    ? rendered
        .map(
          (read) => `${read.enabled ? 1 : 0}:${defer ? 1 : 0}:${read.identity}`,
        )
        .join("\0")
    : "";
  useEffect(() => {
    if (!shownKey) return;
    for (const read of latestRendered.current) {
      if (!read.enabled) continue;
      if (!defer) reads.resume(read.queryKey);
      reads.resumeMore(read.queryKey);
    }
  }, [reads, defer, shownKey]);
  const watchedKey = rendered.some((read) => !read.skipped)
    ? rendered.map((read) => (read.skipped ? "" : read.identity)).join("\0")
    : "";
  useEffect(() => {
    if (!watchedKey) return;
    const stop = latestRendered.current
      .filter((read) => !read.skipped)
      .map((read) => reads.watchMore(read.queryKey));
    return () => stop.forEach((unwatch) => unwatch());
  }, [reads, watchedKey]);
  useEffect(() => {
    if (!idsKey) {
      entries.clear();
      return;
    }
    const kept = new Set(latestRendered.current.map((read) => read.id));
    for (const id of entries.keys()) if (!kept.has(id)) entries.delete(id);
  }, [entries, idsKey]);
  return states;
}
