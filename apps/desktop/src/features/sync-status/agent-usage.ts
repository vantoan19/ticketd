import { useEffect, useState, useSyncExternalStore } from "react";
import { listen } from "@tauri-apps/api/event";
import type { HarnessStatus } from "@/features/chats/client";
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
  identity: z.string().optional(),
  account: z.string().nullable(),
  plan: z.string().nullable(),
  read_at: unixSeconds.nullable(),
  windows: z.array(usageWindow),
});

const harnessUsageUpdate = z.object({
  harness_id: z.string().min(1),
  generation: z.number().int().nonnegative().optional(),
  usage: harnessUsage,
});

export type HarnessUsage = z.infer<typeof harnessUsage>;
export type HarnessUsageUpdate = z.infer<typeof harnessUsageUpdate>;
export type UsageWindow = z.infer<typeof usageWindow>;
export type UsageReading = {
  binding: string | null;
  phase: "idle" | "reading" | "done";
  answer: HarnessUsage | null;
  observation: HarnessUsage | null;
};

export function formatUsageResetTime(reset: number, now: number) {
  const time = new Date(reset);
  const clock = new Intl.DateTimeFormat(undefined, {
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
  }).format(time);
  const today = time.toDateString() === new Date(now).toDateString();
  const localTime = today
    ? clock
    : `${new Intl.DateTimeFormat(undefined, { weekday: "short" }).format(time)} ${clock}`;
  return { localTime, today };
}

export const agentUsageClient = {
  async read(
    harnessId: string,
    options?: { force?: boolean },
  ): Promise<HarnessUsage> {
    return harnessUsage.parse(
      await invoke("chat_harness_usage", {
        harnessId,
        force: options?.force ?? false,
      }),
    );
  },
  async cached(): Promise<HarnessUsageUpdate[]> {
    if (!("__TAURI_INTERNALS__" in window)) return [];
    return z
      .array(harnessUsageUpdate)
      .parse(await invoke("chat_harness_usage_cached"));
  },
  async listen(
    onUpdate: (update: HarnessUsageUpdate) => void,
  ): Promise<() => void> {
    if (!("__TAURI_INTERNALS__" in window)) return () => {};
    return listen("chat-harness-usage", ({ payload }) => {
      const parsed = harnessUsageUpdate.safeParse(payload);
      if (parsed.success) onUpdate(parsed.data);
    });
  },
};

function idle(binding: string | null): UsageReading {
  return { binding, phase: "idle", answer: null, observation: null };
}

function bindingOf(agent: HarnessStatus) {
  return agent.supports_usage && agent.status === "ready"
    ? JSON.stringify([
        agent.id,
        agent.version,
        agent.path,
        agent.usage_generation,
      ])
    : null;
}

function complete(
  previous: UsageReading,
  answer: HarnessUsage | null,
  phase: "done" | "reading" = "done",
): UsageReading {
  const observation = previous.observation;
  const confirmed =
    answer !== null &&
    observation !== null &&
    (answer.identity || observation.identity
      ? !!answer.identity && answer.identity === observation.identity
      : !!answer.account && answer.account === observation.account) &&
    (["account", "plan"] as const).every(
      (field) => answer[field] === null || answer[field] === observation[field],
    );
  const usable =
    answer?.state === "reported" &&
    answer.read_at !== null &&
    answer.windows.some(
      (window) =>
        window.resets_at === null || window.resets_at * 1000 > Date.now(),
    );
  const retained = confirmed && answer.state === "unavailable";
  return {
    ...previous,
    phase,
    answer,
    observation: usable ? answer : retained ? observation : null,
  };
}

type Reader = {
  epoch: number;
  generation: number;
  pending: { epoch: number; read: Promise<void> } | null;
  state: UsageReading;
};

function usageStore() {
  let configured = false;
  let snapshot: ReadonlyMap<string, UsageReading> = new Map();
  const readers = new Map<string, Reader>();
  const pendingCached = new Map<string, HarnessUsageUpdate>();
  const pendingLive = new Set<string>();
  const listeners = new Set<() => void>();

  function publish(id: string, reader: Reader, state: UsageReading) {
    reader.state = state;
    snapshot = new Map(snapshot).set(id, state);
    listeners.forEach((notify) => notify());
  }

  function request(id: string, force: boolean) {
    const reader = readers.get(id);
    if (!reader?.state.binding || reader.pending?.epoch === reader.epoch)
      return;
    const expected = reader.epoch;
    publish(id, reader, { ...reader.state, phase: "reading" });
    // Let a superseded native process finish before starting another.
    const read = (reader.pending?.read ?? Promise.resolve())
      .then(async () => {
        if (expected !== reader.epoch) return;
        const answer = await (
          force
            ? agentUsageClient.read(id, { force: true })
            : agentUsageClient.read(id)
        ).catch(() => null);
        if (expected === reader.epoch)
          publish(id, reader, complete(reader.state, answer));
      })
      .finally(() => {
        if (reader.pending?.read === read) reader.pending = null;
      });
    reader.pending = { epoch: expected, read };
  }

  return {
    getSnapshot: () => snapshot,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
    configure(agents: readonly HarnessStatus[], shown: boolean) {
      if (agents.length > 0) configured = true;
      const current = new Map(agents.map((agent) => [agent.id, agent]));
      for (const id of current.keys()) {
        if (!readers.has(id))
          readers.set(id, {
            epoch: 0,
            generation: 0,
            pending: null,
            state: idle(null),
          });
      }
      for (const [id, reader] of readers) {
        const agent = current.get(id);
        const binding = agent ? bindingOf(agent) : null;
        reader.generation = agent?.usage_generation ?? 0;
        const changed = binding !== reader.state.binding;
        if (changed) {
          reader.epoch++;
          const stashed =
            binding !== null && reader.state.binding === null
              ? pendingCached.get(id)
              : undefined;
          pendingCached.delete(id);
          publish(
            id,
            reader,
            stashed && (stashed.generation ?? 0) >= reader.generation
              ? complete(idle(binding), stashed.usage)
              : idle(binding),
          );
        }
        if (binding !== null && shown && reader.state.phase === "idle") {
          request(id, false);
        }
      }
      if (configured) {
        pendingCached.clear();
        pendingLive.clear();
      }
    },
    hydrate(updates: readonly HarnessUsageUpdate[]) {
      for (const update of updates) {
        const id = update.harness_id;
        const reader = readers.get(id);
        if (!reader) {
          if (!configured && !pendingLive.has(id))
            pendingCached.set(id, update);
          continue;
        }
        if (
          !reader.state.binding ||
          reader.state.phase !== "idle" ||
          (update.generation ?? 0) < reader.generation
        )
          continue;
        publish(id, reader, complete(reader.state, update.usage));
      }
    },
    receive(update: HarnessUsageUpdate) {
      const id = update.harness_id;
      const reader = readers.get(id);
      if (!reader) {
        if (!configured) {
          pendingLive.add(id);
          pendingCached.set(id, update);
        }
        return;
      }
      if (!reader.state.binding || (update.generation ?? 0) < reader.generation)
        return;
      // Preserve the reading indicator until an explicit caller's force refresh settles.
      const phase = reader.pending?.epoch === reader.epoch ? "reading" : "done";
      publish(id, reader, complete(reader.state, update.usage, phase));
    },
    refresh(id: string) {
      request(id, true);
    },
  };
}

export function useAgentUsage(
  agents: readonly HarnessStatus[],
  visible: boolean,
) {
  const [store] = useState(usageStore);
  const readings = useSyncExternalStore(store.subscribe, store.getSnapshot);
  useEffect(() => {
    store.configure(agents, visible);
  }, [agents, store, visible]);
  useEffect(() => {
    let active = true;
    void agentUsageClient
      .cached()
      .then((updates) => {
        if (active && updates.length) store.hydrate(updates);
      })
      .catch(() => undefined);
    let stop: (() => void) | undefined;
    void agentUsageClient
      .listen((update) => {
        if (active) store.receive(update);
      })
      .then((unlisten) => {
        if (active) stop = unlisten;
        else unlisten();
      })
      .catch(() => undefined);
    return () => {
      active = false;
      stop?.();
    };
  }, [store]);
  return {
    reading(agent: HarnessStatus) {
      const reading = readings.get(agent.id);
      return reading?.binding === bindingOf(agent) ? reading : undefined;
    },
    refresh: store.refresh,
  };
}
