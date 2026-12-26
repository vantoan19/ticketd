import { CancelledError, useQueries } from "@tanstack/react-query";
import { describeFailure } from "@/lib/api/describe-failure";
import { readKey, type ReadSpec } from "./catalog";
import { useLatest } from "./read-state";
import { useReads } from "./reads-context";
import { useVisible } from "./visibility-context";

export type BatchedRead<V> = {
  readonly kind: "read";
  readonly key: string;
  readonly limit: number;
  readonly call: (ids: string[]) => Promise<ReadonlyMap<string, V>>;
  readonly failure: string;
  /** Recheck this visible value on a poll even when the Workspace token is stable. */
  readonly pollWhile?: (value: unknown) => boolean;
};

/** Each ID owns one cache entry. Fetches started together share the native batch. */
export function useReadMany<V>(
  spec: BatchedRead<V> | ReadSpec<string, V>,
  ids: string[],
  active = true,
) {
  const reads = useReads("useReadMany");
  const shown = useVisible() && active;
  const unique = [...new Set(ids)];
  const queries = useQueries(
    {
      queries: unique.map((id) => ({
        queryKey: readKey(spec, id),
        queryFn: ({ signal }: { signal: AbortSignal }) =>
          reads.gate(() => {
            if (signal.aborted) {
              throw new CancelledError({ revert: true, silent: true });
            }
            return "limit" in spec
              ? reads.batch(spec, id, signal)
              : spec.call(id);
          }),
        enabled: (query: Parameters<typeof reads.mayRead>[0]) =>
          shown && reads.mayRead(query),
        meta: {
          visible: shown,
          ...("pollWhile" in spec && { pollWhile: spec.pollWhile }),
        },
      })),
    },
    reads.client,
  );
  const outcomes = new Map(
    unique.map((id, index) => [id, queries[index]] as const),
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
  return {
    shown,
    value: (id: string) => outcomes.get(id)?.data,
    current: (id: string) => {
      const entry = outcomes.get(id);
      return Boolean(entry?.isSuccess && !entry.isStale);
    },
    failure: (id: string) => {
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
    retry,
  };
}
