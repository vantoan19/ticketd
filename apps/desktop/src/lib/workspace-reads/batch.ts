import type { BatchedRead } from "./use-read-many";

type Queue = { flush: () => void; enqueued: boolean };

/** Transport batching only. TanStack owns the value, failure and retry of each ID. */
export function createBatchReads() {
  const enqueue = new WeakMap<
    object,
    (id: string, signal: AbortSignal) => Promise<unknown>
  >();

  function batchFor<V>(spec: BatchedRead<V>) {
    const waiting: {
      id: string;
      signal: AbortSignal;
      resolve: (value: V | null) => void;
      reject: (reason: unknown) => void;
    }[] = [];
    const queue: Queue = {
      enqueued: false,
      flush() {
        queue.enqueued = false;
        const live = waiting.splice(0).filter(({ signal, reject }) => {
          if (signal.aborted) reject(signal.reason);
          return !signal.aborted;
        });
        const ids = [...new Set(live.map(({ id }) => id))];
        const readers = new Map(ids.map((id) => [id, [] as typeof waiting]));
        for (const reader of live) readers.get(reader.id)?.push(reader);
        for (let offset = 0; offset < ids.length; offset += spec.limit) {
          const group = ids.slice(offset, offset + spec.limit);
          void spec.call(group).then(
            (found) => {
              for (const id of group) {
                const outcome = found.get(id);
                for (const reader of readers.get(id) ?? []) {
                  if (outcome instanceof Error) reader.reject(outcome);
                  else reader.resolve(outcome ?? null);
                }
              }
            },
            (reason: unknown) => {
              for (const id of group)
                for (const reader of readers.get(id) ?? [])
                  reader.reject(reason);
            },
          );
        }
      },
    };
    const add = (id: string, signal: AbortSignal) =>
      new Promise<V | null>((resolve, reject) => {
        waiting.push({ id, signal, resolve, reject });
        if (!queue.enqueued) {
          queue.enqueued = true;
          queueMicrotask(queue.flush);
        }
      });
    enqueue.set(spec, add);
    return add;
  }

  return function batch<V>(
    spec: BatchedRead<V>,
    id: string,
    signal: AbortSignal,
  ): Promise<V | null> {
    // The queue and its result type are owned by this immutable read spec.
    const known = enqueue.get(spec) as
      ((id: string, signal: AbortSignal) => Promise<V | null>) | undefined;
    return (known ?? batchFor(spec))(id, signal);
  };
}
