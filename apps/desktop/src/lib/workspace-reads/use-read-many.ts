import { useCallback, useMemo, useState } from "react";
import { useQueries } from "@tanstack/react-query";
import { describeFailure } from "@/lib/api/describe-failure";
import { readKey, type ReadSpec } from "./catalog";
import { useLatest } from "./read-state";
import { useReads } from "./reads-context";
import { useVisible } from "./visibility-context";

export type BatchedRead<V> = {
  readonly kind: "read";
  readonly key: string;
  readonly limit: number;
  /** An omitted ID is absent. An Error rejects only that ID. */
  readonly call: (ids: string[]) => Promise<ReadonlyMap<string, V | Error>>;
  readonly failure: string;
  /** Recheck this visible value on a poll even when the Workspace token is stable. */
  readonly pollWhile?: (value: unknown) => boolean;
};

function createStableValueCache<V>() {
  let prevIds: readonly string[] = [];
  let prevValues: readonly (V | null | undefined)[] = [];
  let prevFn: (id: string) => V | null | undefined = () => undefined;
  return (
    ids: readonly string[],
    queries: readonly { data?: V | null | undefined }[],
  ) => {
    const changed =
      ids.length !== prevIds.length ||
      ids.some(
        (id, index) =>
          id !== prevIds[index] ||
          !Object.is(queries[index]?.data, prevValues[index]),
      );
    if (changed) {
      prevIds = ids;
      prevValues = ids.map((_, index) => queries[index]?.data);
      const byId = new Map<string, V | null | undefined>(
        ids.map((id, index) => [id, prevValues[index]]),
      );
      prevFn = (id: string) => byId.get(id);
    }
    return prevFn;
  };
}

/** Each ID owns one cache entry. Fetches started together share the native batch. */
export function useReadMany<V>(
  spec: BatchedRead<V> | ReadSpec<string, V>,
  ids: string[],
  active = true,
) {
  const reads = useReads("useReadMany");
  const shown = useVisible() && active;
  const idsKey = ids.length === 0 ? "" : `\x01${ids.join("\0")}`;
  const unique = useMemo(
    () => (idsKey === "" ? [] : [...new Set(idsKey.slice(1).split("\0"))]),
    [idsKey],
  );
  const queryOptions = useMemo(
    () =>
      unique.map((id) => ({
        queryKey: readKey(spec, id),
        queryFn: ({ signal }: { signal: AbortSignal }) =>
          reads.gate(
            () =>
              "limit" in spec ? reads.batch(spec, id, signal) : spec.call(id),
            signal,
          ),
        enabled: (query: Parameters<typeof reads.mayRead>[0]) =>
          shown && reads.mayRead(query),
        meta: {
          visible: shown,
          ...("pollWhile" in spec && { pollWhile: spec.pollWhile }),
        },
      })),
    [unique, spec, reads, shown],
  );
  const queries = useQueries(
    {
      queries: queryOptions,
    },
    reads.client,
  );
  const outcomes = useMemo(
    () => new Map(unique.map((id, index) => [id, queries[index]] as const)),
    [unique, queries],
  );
  // Keep `.value` referentially stable while underlying query data entries are unchanged,
  // without triggering a synchronous re-render via render-time setState.
  const [resolveValueFn] = useState(() => createStableValueCache<V>());
  const valueFn = resolveValueFn(unique, queries);
  const current = useCallback(
    (id: string) => {
      const entry = outcomes.get(id);
      return Boolean(entry?.isSuccess && !entry.isStale);
    },
    [outcomes],
  );
  const failure = useCallback(
    (id: string) => {
      const entry = outcomes.get(id);
      const error =
        entry?.error ??
        (entry?.isPending ? reads.failure(readKey(spec, id)) : undefined);
      return error == null
        ? undefined
        : describeFailure(
            error,
            typeof spec.failure === "string" ? spec.failure : spec.failure(id),
          );
    },
    [outcomes, reads, spec],
  );
  const retry = useLatest(async (id?: string) => {
    if (!shown) return;
    const keys = id === undefined ? unique : [id];
    await Promise.all(
      keys.map((key) => {
        const refetch = outcomes.get(key)?.refetch;
        if (refetch) return reads.reread(readKey(spec, key), refetch);
      }),
    );
  });
  return useMemo(
    () => ({
      shown,
      value: valueFn,
      current,
      failure,
      retry,
    }),
    [shown, valueFn, current, failure, retry],
  );
}
