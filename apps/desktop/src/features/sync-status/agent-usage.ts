import { useEffect, useState, useSyncExternalStore } from "react";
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

export type HarnessUsage = z.infer<typeof harnessUsage>;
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
  async read(harnessId: string): Promise<HarnessUsage> {
    return harnessUsage.parse(
      await invoke("chat_harness_usage", { harnessId }),
    );
  },
};

function idle(binding: string | null): UsageReading {
  return { binding, phase: "idle", answer: null, observation: null };
}

function bindingOf(agent: HarnessStatus) {
  return agent.supports_usage && agent.status === "ready"
    ? JSON.stringify([agent.id, agent.version, agent.path])
    : null;
}

function complete(
  previous: UsageReading,
  answer: HarnessUsage | null,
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
    phase: "done",
    answer,
    observation: usable ? answer : retained ? observation : null,
  };
}

type Reader = {
  epoch: number;
  pending: { epoch: number; read: Promise<void> } | null;
  state: UsageReading;
};

function usageStore() {
  let visible = false;
  let snapshot: ReadonlyMap<string, UsageReading> = new Map();
  const readers = new Map<string, Reader>();
  const listeners = new Set<() => void>();

  function publish(id: string, reader: Reader, state: UsageReading) {
    reader.state = state;
    snapshot = new Map(snapshot).set(id, state);
    listeners.forEach((notify) => notify());
  }

  function refresh(id: string) {
    const reader = readers.get(id);
    if (!reader?.state.binding || reader.pending?.epoch === reader.epoch)
      return;
    const expected = reader.epoch;
    publish(id, reader, { ...reader.state, phase: "reading" });
    // Let a superseded native process finish before starting another.
    const read = (reader.pending?.read ?? Promise.resolve())
      .then(async () => {
        if (expected !== reader.epoch) return;
        const answer = await agentUsageClient.read(id).catch(() => null);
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
      const bindings = new Map(
        agents.map((agent) => [agent.id, bindingOf(agent)]),
      );
      for (const id of bindings.keys()) {
        if (!readers.has(id))
          readers.set(id, { epoch: 0, pending: null, state: idle(null) });
      }
      const opened = shown && !visible;
      visible = shown;
      for (const [id, reader] of readers) {
        const binding = bindings.get(id) ?? null;
        const changed = binding !== reader.state.binding;
        if (changed || (opened && reader.state.phase !== "idle")) {
          reader.epoch++;
          publish(id, reader, idle(binding));
        }
        if (binding !== null && shown && (opened || changed)) refresh(id);
      }
    },
    windowFocused() {
      for (const [id, reader] of readers) {
        const binding = reader.state.binding;
        if (!binding) continue;
        // A login can change outside ticketd while the window is unfocused.
        if (reader.state.phase !== "idle") {
          reader.epoch++;
          publish(id, reader, idle(binding));
        }
        if (visible) refresh(id);
      }
    },
    refresh,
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
    window.addEventListener("focus", store.windowFocused);
    return () => window.removeEventListener("focus", store.windowFocused);
  }, [store]);
  return {
    reading(agent: HarnessStatus) {
      const reading = readings.get(agent.id);
      return reading?.binding === bindingOf(agent) ? reading : undefined;
    },
    refresh: store.refresh,
  };
}
