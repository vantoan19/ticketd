import { useEffect, useMemo, useSyncExternalStore } from "react";
import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";

const unixSeconds = z.number().int().min(0).max(253402300799);
const usageWindow = z.object({
  label: z.string().min(1),
  used_percent: z.number().min(0).max(100),
  resets_at: unixSeconds.nullable(),
});

const harnessUsage = z.object({
  state: z.enum(["reported", "not_reported", "unavailable", "signed_out"]),
  account: z.string().nullable(),
  plan: z.string().nullable(),
  read_at: unixSeconds.nullable(),
  windows: z.array(usageWindow),
});

export type HarnessUsage = z.infer<typeof harnessUsage>;
export type UsageWindow = z.infer<typeof usageWindow>;
export type UsageReading =
  | { phase: "idle" | "reading" | "unavailable" }
  | { phase: "done"; usage: HarnessUsage };

export const agentUsageClient = {
  async read(harnessId: string): Promise<HarnessUsage> {
    return harnessUsage.parse(
      await invoke("chat_harness_usage", { harnessId }),
    );
  },
};

function usageReader(id: string) {
  let snapshot: UsageReading = { phase: "idle" };
  let epoch = 0;
  let pending: { epoch: number; read: Promise<void> } | null = null;
  const listeners = new Set<() => void>();

  function publish(next: UsageReading) {
    snapshot = next;
    listeners.forEach((notify) => notify());
  }

  function invalidate() {
    epoch++;
    if (snapshot.phase !== "idle") publish({ phase: "idle" });
  }

  function refresh() {
    if (pending?.epoch === epoch) return;
    const expected = epoch;
    publish({ phase: "reading" });
    // A different account may need a new read while the old process finishes.
    // Keep one native process in flight and skip reads superseded in the queue.
    const read = (pending?.read ?? Promise.resolve())
      .then(async () => {
        if (expected !== epoch) return;
        try {
          const usage = await agentUsageClient.read(id);
          if (expected === epoch) publish({ phase: "done", usage });
        } catch {
          if (expected === epoch) publish({ phase: "unavailable" });
        }
      })
      .finally(() => {
        if (pending?.read === read) pending = null;
      });
    pending = { epoch: expected, read };
  }

  return {
    getSnapshot: () => snapshot,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
    refresh,
    invalidate,
  };
}

/** A null binding means readiness does not currently permit this harness's usage read. */
export function useAgentUsage(
  id: string,
  binding: string | null,
  visible: boolean,
) {
  const reader = useMemo(() => usageReader(id), [id]);
  const reading = useSyncExternalStore(reader.subscribe, reader.getSnapshot);
  useEffect(() => {
    reader.invalidate();
    return reader.invalidate;
  }, [binding, reader]);
  useEffect(() => {
    if (binding !== null && visible) reader.refresh();
    const onFocus = () => {
      reader.invalidate();
      if (binding !== null && visible) reader.refresh();
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [binding, reader, visible]);
  return {
    reading: binding === null ? ({ phase: "idle" } as const) : reading,
    refresh: reader.refresh,
  };
}
