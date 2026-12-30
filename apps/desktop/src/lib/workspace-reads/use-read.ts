import { useEffect, useMemo, useRef } from "react";
import { useQuery } from "@tanstack/react-query";
import { readKey, skip, words, type ReadSpec, type Skip } from "./catalog";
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

/**
 * Reads `spec` with `args` (or nothing yet, with `skip`). Views using the same
 * read and arguments share one entry and one call. It fetches when it has no
 * value, after a change, after an own write or on `retry()`, and never while
 * hidden. A failed re-read keeps the last value. A read that failed is read
 * again only by `retry()`, by a change or write while it is shown, or when it
 * is shown after a change it missed (not because another view of it mounted).
 */
export function useRead<A, V>(
  spec: ReadSpec<A, V>,
  args: A | Skip,
  {
    active = true,
    defer = false,
    keepPreviousData = false,
    discardWhenUnused = false,
  }: ReadOptions & { discardWhenUnused?: boolean } = {},
): ReadState<V> {
  const reads = useReads("useRead");
  const visible = useVisible();
  const skipped = args === skip;
  const enabled = !skipped && visible && active;
  // Properties are tracked: a view re-renders only for the ones it reads here.
  // Memoize by (spec, args) identity so primitives and memoized arg objects
  // skip repeated JSON.stringify + JSON.parse on re-renders.
  const keyCache = useMemo(() => {
    const isPrimitive =
      args === undefined ||
      args === null ||
      args === skip ||
      typeof args !== "object";
    const key = readKey(spec, args);
    return {
      isPrimitive,
      identity: JSON.stringify(key),
      primitiveQueryKey: isPrimitive ? (key as unknown[]) : null,
    };
  }, [spec, args]);
  const identity = keyCache.identity;
  const parsedKey = useMemo(
    () => (keyCache.isPrimitive ? null : (JSON.parse(identity) as unknown[])),
    [keyCache.isPrimitive, identity],
  );
  const queryKey = keyCache.primitiveQueryKey ?? parsedKey!;
  const lastReady = useRef<string | null>(null);
  const placeholderData = useKeepPreviousPlaceholder(
    reads,
    spec,
    queryKey,
    lastReady,
    skipped,
    keepPreviousData,
  );
  const query = useQuery(
    {
      queryKey,
      queryFn: () => reads.gate(() => spec.call(args as A)),
      enabled: (entry) => enabled && reads.mayRead(entry),
      // Do not notify hidden views of shared cache updates; keep discardWhenUnused entries from gcTime: 0 eviction.
      subscribed: visible || discardWhenUnused,
      placeholderData,
      ...(discardWhenUnused && { gcTime: 0 }),
      meta: { visible: enabled, defer, pollWhile: spec.pollWhile },
    },
    reads.client,
  );
  useEffect(() => {
    if (skipped) lastReady.current = null;
    else if (query.data !== undefined && !query.isPlaceholderData)
      lastReady.current = identity;
  });
  const { failure } = useFailure(
    query,
    identity,
    skipped ? "" : words(spec.failure, args as A),
  );
  const resume = useLatest(() => {
    if (enabled && !defer) reads.resume(queryKey);
  });
  useEffect(resume, [enabled, defer, resume]);
  const refetch = query.refetch;
  // Retry reads only what is read now: a leftover button (for a Ticket that has
  // closed, or a hidden view) must not call the read or touch the entry. It
  // resolves once a read made after it has answered (`Reads.reread`).
  const retry = useLatest(async () => {
    if (enabled) await reads.reread(queryKey, refetch);
  });
  return withCurrent(
    {
      value: skipped ? undefined : query.data,
      failure: skipped ? null : failure,
      retry,
      status: skipped
        ? "idle"
        : statusOf(
            query.data !== undefined,
            failure !== null,
            enabled,
            query.isPlaceholderData,
          ),
    },
    // A failed re-read leaves the value as old as the change that asked for it,
    // though a read that waits for the next change is not "stale" to TanStack.
    () =>
      !skipped &&
      query.data !== undefined &&
      !query.isPlaceholderData &&
      !query.isStale &&
      !query.isRefetchError,
  );
}
