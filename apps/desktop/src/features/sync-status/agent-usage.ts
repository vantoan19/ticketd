import { useEffect, useState, useSyncExternalStore } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  useChatClient,
  type ChatClient,
  type HarnessStatus,
} from "@/features/chats/client";
import { z } from "zod";
import { useTrackedCodexAccounts } from "@/features/settings/agent-checks";
import { invoke } from "@/lib/api/bridge-failure";
import { useNow } from "@/lib/use-now";

export const USAGE_FRESH_MS = 3 * 60_000;
const USAGE_EXPIRY_MS = 15 * 60_000;

const unixSeconds = z.number().int().min(0).max(253402300799);
const usageWindow = z.object({
  label: z.string().min(1),
  used_percent: z.number().min(0).max(100),
  resets_at: unixSeconds.nullable(),
  scope: z
    .union([
      z.literal("account"),
      z.object({ model: z.string().min(1).nullable() }),
    ])
    .optional(),
});

const harnessUsage = z.object({
  state: z.enum([
    "reported",
    "not_reported",
    "unavailable",
    "signed_out",
    "identity_unknown",
  ]),
  identity: z.string().optional(),
  account: z.string().nullable(),
  plan: z.string().nullable(),
  read_at: unixSeconds.nullable(),
  windows: z.array(usageWindow),
});

const harnessUsageUpdate = z.object({
  harness_id: z.string().min(1),
  account_id: z.string().uuid().optional(),
  generation: z.number().int().nonnegative().optional(),
  usage: harnessUsage,
  previous: harnessUsage.optional(),
});

export type HarnessUsage = z.infer<typeof harnessUsage>;
export type HarnessUsageUpdate = z.infer<typeof harnessUsageUpdate>;
export type UsageWindow = z.infer<typeof usageWindow>;

export function tightestUsage(windows: readonly UsageWindow[]) {
  return windows.reduce<UsageWindow | undefined>(
    (most, window) =>
      !most || window.used_percent > most.used_percent ? window : most,
    undefined,
  );
}
export type UsageReading = {
  binding: string | null;
  phase: "idle" | "reading" | "done";
  answer: HarnessUsage | null;
  observation: HarnessUsage | null;
};

function usageDeadlines(usage: HarnessUsage): number[] {
  if (usage.read_at === null) return [];
  const read = usage.read_at * 1000;
  const expires = read + USAGE_EXPIRY_MS;
  return [
    read + USAGE_FRESH_MS,
    ...usage.windows.map((window) =>
      Math.min(expires, (window.resets_at ?? Infinity) * 1000),
    ),
  ];
}

export function useUsageNow(readings: ReadonlyMap<string, UsageReading>) {
  const minute = useNow();
  const [timer, setTimer] = useState(Date.now);
  const now = Math.max(minute, timer);
  let next = Infinity;
  for (const { observation } of readings.values()) {
    if (!observation) continue;
    for (const deadline of usageDeadlines(observation)) {
      if (deadline > now) next = Math.min(next, deadline);
    }
  }
  useEffect(() => {
    if (!Number.isFinite(next)) return;
    const timeout = window.setTimeout(
      () => setTimer(Date.now()),
      Math.max(0, next - Date.now()),
    );
    return () => window.clearTimeout(timeout);
  }, [next]);
  return now;
}

export function visibleUsageWindows(
  reading: UsageReading | undefined,
  now: number,
) {
  const observation = reading?.observation;
  if (
    observation?.read_at == null ||
    now >= observation.read_at * 1000 + USAGE_EXPIRY_MS
  )
    return [];
  const stale = now >= observation.read_at * 1000 + USAGE_FRESH_MS;
  if (stale && !observation.identity) return [];
  return observation.windows.filter(
    (window) => window.resets_at === null || window.resets_at * 1000 > now,
  );
}

function subscribeOnline(listener: () => void) {
  window.addEventListener("online", listener);
  window.addEventListener("offline", listener);
  return () => {
    window.removeEventListener("online", listener);
    window.removeEventListener("offline", listener);
  };
}

export function useUsageOnline() {
  return useSyncExternalStore(subscribeOnline, () => navigator.onLine);
}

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

function usageKey(harnessId: string, accountId?: string) {
  return accountId ? JSON.stringify([harnessId, accountId]) : harnessId;
}

function bindingOf(agent: HarnessStatus) {
  return agent.supports_usage && agent.status === "ready"
    ? JSON.stringify([
        usageKey(agent.id, agent.account_id),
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
    !!answer.identity &&
    answer.identity === observation.identity &&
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

/** Capture the provider results already written by an awaited Force refresh. */
export async function readUsageSnapshot() {
  const updates = await agentUsageClient.cached();
  return {
    now: Date.now(),
    reading(agent: HarnessStatus) {
      const binding = bindingOf(agent);
      const update = updates.find(
        ({ harness_id, account_id, generation }) =>
          harness_id === agent.id &&
          account_id === agent.account_id &&
          (generation ?? 0) === (agent.usage_generation ?? 0),
      );
      if (!binding || !update) return undefined;
      return complete(
        { ...idle(binding), observation: update.previous ?? null },
        update.usage,
      );
    },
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
  let consumers = 0;
  let disconnect: (() => void) | undefined;
  let snapshot: ReadonlyMap<string, UsageReading> = new Map();
  const readers = new Map<string, Reader>();
  const pendingCached = new Map<string, HarnessUsageUpdate>();
  let observation = 0;
  const observedAt = new Map<string, number>();
  const listeners = new Set<() => void>();

  function publish(id: string, reader: Reader, state: UsageReading) {
    reader.state = state;
    snapshot = new Map(snapshot).set(id, state);
    listeners.forEach((notify) => notify());
  }

  function request(id: string) {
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
        if (expected === reader.epoch) {
          observedAt.set(id, ++observation);
          publish(id, reader, complete(reader.state, answer));
        }
      })
      .finally(() => {
        if (reader.pending?.read === read) reader.pending = null;
      });
    reader.pending = { epoch: expected, read };
  }

  const store = {
    getSnapshot: () => snapshot,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
    connect() {
      consumers++;
      if (consumers === 1) {
        let active = true;
        const seen = observation;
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
        void agentUsageClient
          .cached()
          .then((updates) => {
            if (active) store.hydrate(updates, seen);
          })
          .catch(() => undefined);
        disconnect = () => {
          active = false;
          stop?.();
        };
      }
      return () => {
        consumers--;
        if (consumers === 0) disconnect?.();
      };
    },
    configure(agents: readonly HarnessStatus[], shown: boolean) {
      if (agents.length > 0) configured = true;
      const current = new Map(
        agents.map((agent) => [usageKey(agent.id, agent.account_id), agent]),
      );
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
          const stashed = binding === null ? undefined : pendingCached.get(id);
          if (binding !== null) pendingCached.delete(id);
          publish(
            id,
            reader,
            stashed && (stashed.generation ?? 0) === reader.generation
              ? complete(
                  { ...idle(binding), observation: stashed.previous ?? null },
                  stashed.usage,
                )
              : idle(binding),
          );
        }
        if (
          binding !== null &&
          shown &&
          !agent?.account_id &&
          reader.state.phase === "idle"
        ) {
          request(id);
        }
      }
    },
    hydrate(updates: readonly HarnessUsageUpdate[], seen: number) {
      for (const update of updates) {
        const id = usageKey(update.harness_id, update.account_id);
        if ((observedAt.get(id) ?? 0) > seen) continue;
        const reader = readers.get(id);
        if (!reader?.state.binding) {
          if (reader || !configured || update.account_id)
            pendingCached.set(id, update);
          continue;
        }
        if (
          reader.state.phase === "reading" ||
          (update.generation ?? 0) !== reader.generation
        )
          continue;
        publish(
          id,
          reader,
          complete(
            { ...reader.state, observation: update.previous ?? null },
            update.usage,
          ),
        );
      }
    },
    receive(update: HarnessUsageUpdate) {
      const id = usageKey(update.harness_id, update.account_id);
      const reader = readers.get(id);
      if (!reader) {
        if (!configured || update.account_id) {
          observedAt.set(id, ++observation);
          pendingCached.set(id, update);
        }
        return;
      }
      const generation = update.generation ?? 0;
      if (generation < reader.generation) return;
      observedAt.set(id, ++observation);
      if (!reader.state.binding || generation > reader.generation) {
        // A usage push can arrive before React binds the readiness update that enabled it.
        pendingCached.set(id, update);
        return;
      }
      // Keep the reading indicator active while the direct read is pending.
      const phase = reader.pending?.epoch === reader.epoch ? "reading" : "done";
      publish(
        id,
        reader,
        complete(
          {
            ...reader.state,
            observation: update.previous ?? reader.state.observation,
          },
          update.usage,
          phase,
        ),
      );
    },
  };
  return store;
}

const stores = new WeakMap<ChatClient, ReturnType<typeof usageStore>>();

function storeFor(client: ChatClient) {
  let store = stores.get(client);
  if (!store) {
    store = usageStore();
    stores.set(client, store);
  }
  return store;
}

export function useAgentUsage(
  agents: readonly HarnessStatus[],
  visible: boolean,
) {
  const client = useChatClient();
  const store = storeFor(client);
  const readings = useSyncExternalStore(store.subscribe, store.getSnapshot);
  const accounts = useTrackedCodexAccounts([]);
  useEffect(() => {
    const named = [...accounts.values()].flatMap(({ account_id, status }) =>
      account_id && status ? [{ ...status, account_id }] : [],
    );
    // The native scheduler owns probes and applies the desktop focus and visibility rules.
    store.configure(
      [...agents, ...named],
      visible && !client.onHarnessReadiness,
    );
  }, [accounts, agents, client, store, visible]);
  useEffect(() => store.connect(), [store]);
  const now = useUsageNow(readings);
  return {
    now,
    reading(agent: HarnessStatus) {
      const reading = readings.get(usageKey(agent.id, agent.account_id));
      return reading?.binding === bindingOf(agent) ? reading : undefined;
    },
  };
}
