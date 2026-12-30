import { useEffect, useSyncExternalStore, useState } from "react";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useNow } from "@/lib/use-now";
import { useChatClient } from "@/features/chats/client-core";
import type {
  ChatClient,
  HarnessOptions,
  HarnessReadiness,
  HarnessSnapshot,
  HarnessStatus,
  HarnessUsage,
} from "@/features/chats/client";
import {
  USAGE_EXPIRY_MS,
  USAGE_FRESH_MS,
  harnessTargetKey,
  registerHarnessStoreFactory,
} from "@/features/chats/harness-store-bridge";

export { USAGE_EXPIRY_MS, USAGE_FRESH_MS, harnessTargetKey };

export type UsageReading = {
  phase: "idle" | "reading" | "done";
  answer: HarnessUsage | null;
  observation: HarnessUsage | null;
};

export type TargetCatalog = {
  options: HarnessOptions | null;
  error: string | null;
  stale: boolean;
  version: string | null;
  phase: "idle" | "loading" | "done";
};

export type HarnessTargetSnapshot = {
  harnessId: string;
  accountId: string | undefined;
  seq: number;
  targetSeq: number;
  status: HarnessStatus | null;
  usage: UsageReading | null;
  catalog: TargetCatalog;
  paused: boolean;
  removed: boolean;
  refreshing: boolean;
};

export type AgentChecks = {
  harnesses: HarnessStatus[];
  forcing: boolean;
  complete: boolean;
} & (
  | { phase: "idle" | "loading" | "done" }
  | { phase: "failed"; failure: FailureDescription }
);

export function completeUsage(
  observation: HarnessUsage | null,
  answer: HarnessUsage | null,
  phase: "done" | "reading" = "done",
): UsageReading {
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
    phase,
    answer,
    observation: usable ? answer : retained ? observation : null,
  };
}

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

const idleCatalog = (version: string | null = null): TargetCatalog => ({
  options: null,
  error: null,
  stale: false,
  version,
  phase: "idle",
});

const unavailableOptions = (
  harnessId: string,
  message: string,
): HarnessOptions => ({
  harness_id: harnessId,
  models: [],
  unavailable: message,
});

const needsSignIn = ({ harnesses }: AgentChecks) =>
  harnesses.some(({ status }) => status === "not_signed_in");

function shouldClearUsage(
  prevStatus: HarnessStatus | null,
  nextStatus: HarnessStatus | null,
): boolean {
  return (
    !nextStatus ||
    nextStatus.status !== "ready" ||
    !nextStatus.supports_usage ||
    (prevStatus !== null &&
      (nextStatus.usage_generation ?? 0) !== (prevStatus.usage_generation ?? 0))
  );
}

function sameArray<T>(a: readonly T[], b: readonly T[]): boolean {
  return a.length === b.length && a.every((item, index) => item === b[index]);
}

function sameMap<K, V>(
  a: ReadonlyMap<K, V>,
  b: ReadonlyMap<K, V>,
  equal: (left: V, right: V) => boolean,
): boolean {
  if (a.size !== b.size) return false;
  for (const [key, value] of a) {
    if (!b.has(key)) return false;
    const other = b.get(key);
    if (other === undefined || !equal(value, other)) return false;
  }
  return true;
}

type TargetEntry = {
  harnessId: string;
  accountId: string | undefined;
  seq: number;
  targetSeq: number;
  status: HarnessStatus | null;
  usage: UsageReading | null;
  catalog: TargetCatalog;
  catalogFromSnapshot: boolean;
  paused: boolean;
  removed: boolean;
  refreshCount: number;
  usageRefreshCount: number;
  optionsVersion: number;
  optionsPromise: Promise<HarnessOptions> | null;
};

function createEntry(
  harnessId: string,
  accountId: string | undefined,
): TargetEntry {
  return {
    harnessId,
    accountId,
    seq: -1,
    targetSeq: -1,
    status: null,
    usage: null,
    catalog: idleCatalog(),
    catalogFromSnapshot: false,
    paused: false,
    removed: false,
    refreshCount: 0,
    usageRefreshCount: 0,
    optionsVersion: 0,
    optionsPromise: null,
  };
}

function projectTarget(entry: TargetEntry): HarnessTargetSnapshot {
  return {
    harnessId: entry.harnessId,
    accountId: entry.accountId,
    seq: entry.seq,
    targetSeq: entry.targetSeq,
    status: entry.status,
    usage: entry.usage,
    catalog: entry.catalog,
    paused: entry.paused,
    removed: entry.removed,
    refreshing: entry.refreshCount > 0,
  };
}

function createHarnessStore(client: ChatClient) {
  const entries = new Map<string, TargetEntry>();
  const systemOrder: string[] = [];
  const listeners = new Set<() => void>();
  const views = new Map<symbol, readonly string[]>();
  const activeBatches = new Set<Set<string>>();

  let phase: "idle" | "loading" | "done" | "failed" = "idle";
  let failure: FailureDescription | null = null;
  let complete = false;
  let request = 0;
  let reading:
    { promise: Promise<boolean>; readinessOnly: boolean } | undefined;
  let forcing: Promise<boolean> | undefined;
  let signInRecheck: Promise<boolean> | undefined;
  let unsubscribePush: (() => void) | undefined;
  let hydrationEpoch = 0;

  let tracking = false;
  let sent = "";
  let trackingUncertain = false;

  let checksSnapshot: AgentChecks = {
    phase: "idle",
    harnesses: [],
    forcing: false,
    complete: false,
  };
  let accountsSnapshot: ReadonlyMap<string, HarnessReadiness> = new Map();
  let targetsSnapshot: ReadonlyMap<string, HarnessTargetSnapshot> = new Map();
  let usagesSnapshot: ReadonlyMap<string, UsageReading> = new Map();

  function entryFor(harnessId: string, accountId?: string): TargetEntry {
    const key = harnessTargetKey(harnessId, accountId);
    let entry = entries.get(key);
    if (!entry) {
      entry = createEntry(harnessId, accountId);
      entries.set(key, entry);
    }
    return entry;
  }

  function rebuildSnapshots() {
    const nextHarnesses: HarnessStatus[] = [];
    for (const id of systemOrder) {
      const status = entries.get(id)?.status;
      if (status) nextHarnesses.push(status);
    }
    const nextForcing = Boolean(forcing);
    const nextPhase = phase === "failed" && !failure ? "done" : phase;
    const sameChecks =
      checksSnapshot.phase === nextPhase &&
      checksSnapshot.forcing === nextForcing &&
      checksSnapshot.complete === complete &&
      sameArray(checksSnapshot.harnesses, nextHarnesses) &&
      (nextPhase !== "failed" ||
        (checksSnapshot.phase === "failed" &&
          checksSnapshot.failure === failure));
    if (!sameChecks) {
      checksSnapshot =
        nextPhase === "failed" && failure
          ? {
              phase: "failed",
              failure,
              harnesses: nextHarnesses,
              forcing: nextForcing,
              complete,
            }
          : {
              phase: nextPhase === "failed" ? "done" : nextPhase,
              harnesses: nextHarnesses,
              forcing: nextForcing,
              complete,
            };
    }

    const nextAccounts = new Map<string, HarnessReadiness>();
    const nextTargets = new Map<string, HarnessTargetSnapshot>();
    const nextUsages = new Map<string, UsageReading>();
    for (const [key, entry] of entries) {
      nextTargets.set(key, projectTarget(entry));
      if (entry.usage) nextUsages.set(key, entry.usage);
      if (entry.accountId) {
        nextAccounts.set(entry.accountId, {
          harness_id: entry.harnessId,
          account_id: entry.accountId,
          status: entry.status,
          removed: entry.removed,
        });
      }
    }
    if (
      !sameMap(
        accountsSnapshot,
        nextAccounts,
        (left, right) =>
          left.harness_id === right.harness_id &&
          left.account_id === right.account_id &&
          left.status === right.status &&
          left.removed === right.removed,
      )
    ) {
      accountsSnapshot = nextAccounts;
    }
    if (!sameMap(usagesSnapshot, nextUsages, (left, right) => left === right)) {
      usagesSnapshot = nextUsages;
    }
    targetsSnapshot = nextTargets;
  }

  function publish() {
    rebuildSnapshots();
    listeners.forEach((notify) => notify());
  }

  function invalidateOptionsIfBinaryChanged(
    entry: TargetEntry,
    prevStatus: HarnessStatus | null,
    nextStatus: HarnessStatus | null,
  ): boolean {
    const changed =
      prevStatus !== null && nextStatus !== null
        ? prevStatus.path !== nextStatus.path ||
          prevStatus.version !== nextStatus.version
        : prevStatus === null &&
          nextStatus !== null &&
          entry.catalog.version !== null &&
          nextStatus.version !== null &&
          entry.catalog.version !== nextStatus.version;
    if (changed) {
      entry.optionsVersion++;
      entry.optionsPromise = null;
    }
    return changed;
  }

  function finishRefresh(entry: TargetEntry, withUsage: boolean) {
    entry.refreshCount = Math.max(0, entry.refreshCount - 1);
    if (withUsage) {
      entry.usageRefreshCount = Math.max(0, entry.usageRefreshCount - 1);
      if (entry.usageRefreshCount === 0 && entry.usage?.phase === "reading") {
        entry.usage = { ...entry.usage, phase: "done" };
      }
    }
  }

  function applySnapshot(
    incoming: HarnessSnapshot,
    { recordInActiveBatch = false }: { recordInActiveBatch?: boolean } = {},
  ): HarnessTargetSnapshot {
    const key = harnessTargetKey(incoming.harness_id, incoming.account_id);
    const entry = entryFor(incoming.harness_id, incoming.account_id);
    if (entry.targetSeq >= 0) {
      if (incoming.target_seq < entry.targetSeq) {
        return projectTarget(entry);
      }
      if (
        incoming.target_seq === entry.targetSeq &&
        incoming.seq <= entry.seq &&
        (incoming.seq > 0 || entry.seq > 0)
      ) {
        return projectTarget(entry);
      }
    }

    if (!incoming.account_id && !systemOrder.includes(incoming.harness_id)) {
      systemOrder.push(incoming.harness_id);
    }

    const prevStatus = entry.status;
    entry.seq = incoming.seq;
    entry.targetSeq = incoming.target_seq;
    entry.paused = incoming.paused;
    entry.removed = incoming.removed;
    entry.status = incoming.status;

    const binaryChanged = invalidateOptionsIfBinaryChanged(
      entry,
      prevStatus,
      incoming.status,
    );

    if (incoming.usage !== null) {
      const nextPhase = entry.usageRefreshCount > 0 ? "reading" : "done";
      const baseObservation =
        incoming.usage.previous ?? entry.usage?.observation ?? null;
      entry.usage = completeUsage(
        baseObservation,
        incoming.usage.usage,
        nextPhase,
      );
    } else {
      entry.usage = null;
    }

    if (incoming.catalog.options !== null) {
      const keepLiveFetch =
        incoming.catalog.stale && entry.optionsPromise !== null;
      if (!keepLiveFetch) {
        entry.optionsVersion++;
        entry.optionsPromise = null;
      }
      entry.catalogFromSnapshot = true;
      entry.catalog = {
        options: incoming.catalog.options,
        error: incoming.catalog.error,
        stale: incoming.catalog.stale,
        version: incoming.catalog.version,
        phase: keepLiveFetch ? "loading" : "done",
      };
    } else if (incoming.catalog.error !== null) {
      entry.optionsVersion++;
      entry.optionsPromise = null;
      entry.catalogFromSnapshot = true;
      entry.catalog = {
        options: unavailableOptions(
          incoming.harness_id,
          incoming.catalog.error,
        ),
        error: incoming.catalog.error,
        stale: incoming.catalog.stale,
        version: incoming.catalog.version,
        phase: "done",
      };
    } else if (
      entry.catalogFromSnapshot ||
      binaryChanged ||
      !incoming.status?.usable
    ) {
      if (!incoming.status?.usable) {
        entry.optionsVersion++;
        entry.optionsPromise = null;
      }
      entry.catalogFromSnapshot = false;
      entry.catalog = {
        options: null,
        error: null,
        stale: false,
        version: incoming.catalog.version,
        phase: entry.optionsPromise ? "loading" : "idle",
      };
    }

    if (recordInActiveBatch && !incoming.account_id) {
      for (const batch of activeBatches) {
        batch.add(key);
      }
    }

    if (!incoming.account_id && recordInActiveBatch && !reading && !forcing) {
      phase = "done";
      failure = null;
    }

    return projectTarget(entry);
  }

  function applyReadinessUpdate(update: HarnessReadiness): boolean {
    const accountId = update.account_id;
    if (!accountId) return false;
    const entry = entryFor(update.harness_id, accountId);
    // Do not overwrite an authoritative HarnessSnapshot when push streaming is active.
    if (client.onHarnessSnapshot && entry.targetSeq >= 0) return false;
    const prevStatus = entry.status;
    entry.status = update.status;
    entry.removed = Boolean(update.removed);
    if (invalidateOptionsIfBinaryChanged(entry, prevStatus, update.status)) {
      entry.catalog = idleCatalog(update.status?.version ?? null);
      entry.catalogFromSnapshot = false;
    }
    if (shouldClearUsage(prevStatus, update.status)) {
      entry.usage = null;
    }
    return true;
  }

  function clearRetryableCatalogs() {
    for (const entry of entries.values()) {
      if (
        entry.catalog.error !== null ||
        entry.catalog.stale ||
        entry.catalog.options?.unavailable
      ) {
        entry.optionsVersion++;
        entry.optionsPromise = null;
        entry.catalogFromSnapshot = false;
        entry.catalog = idleCatalog(entry.status?.version ?? null);
      }
    }
  }

  const trackedIds = () => [...new Set([...views.values()].flat())].sort();

  async function track() {
    if (tracking || !client.trackCodexAccounts) return;
    tracking = true;
    // Mounts, unmounts, and picker changes can move several views in one render.
    await Promise.resolve();
    try {
      let failed: string | undefined;
      for (;;) {
        const ids = trackedIds();
        const next = ids.join(",");
        if (next === sent && !trackingUncertain) break;
        const before = new Map(
          ids.map((id) => {
            const entry = entries.get(harnessTargetKey("codex", id));
            return [
              id,
              { status: entry?.status, targetSeq: entry?.targetSeq ?? -1 },
            ];
          }),
        );
        try {
          const results = await client.trackCodexAccounts(ids);
          sent = next;
          trackingUncertain = false;
          failed = undefined;
          let changed = false;
          for (const update of results) {
            const id = update.account_id;
            if (!id) continue;
            const entry = entries.get(harnessTargetKey("codex", id));
            const seen = before.get(id);
            if (
              seen &&
              (entry?.status !== seen.status ||
                (entry?.targetSeq ?? -1) !== seen.targetSeq)
            ) {
              continue;
            }
            if (applyReadinessUpdate(update)) changed = true;
          }
          if (changed) publish();
        } catch {
          trackingUncertain = true;
          if (failed === next && trackedIds().join(",") === next) break;
          failed = next;
        }
      }
    } finally {
      tracking = false;
    }
  }

  const onFocus = () => void track();

  function refresh(force = false, readinessOnly = false): Promise<boolean> {
    void track();
    if (forcing && readinessOnly) {
      signInRecheck ??= forcing.then(() => {
        signInRecheck = undefined;
        return needsSignIn(checksSnapshot) && refresh(false, true);
      });
      return signInRecheck;
    }
    const pending =
      forcing ??
      (force || (readinessOnly && !reading?.readinessOnly)
        ? undefined
        : reading?.promise);
    if (pending) return pending;

    if (force) clearRetryableCatalogs();

    const started = ++request;
    const pushedDuringBatch = new Set<string>();
    const startTargetSeq = new Map<string, number>();
    for (const [key, entry] of entries) {
      if (!entry.accountId) startTargetSeq.set(key, entry.targetSeq);
    }
    activeBatches.add(pushedDuringBatch);
    const batch = readinessOnly
      ? client.harnesses(false, true)
      : client.harnesses(force);
    const read = batch
      .then(
        (harnesses) => {
          if (started !== request) return false;
          const nextOrder: string[] = [];
          for (const id of systemOrder) {
            if (
              harnesses.some((row) => row.id === id) ||
              pushedDuringBatch.has(id)
            ) {
              nextOrder.push(id);
            }
          }
          for (const status of harnesses) {
            if (!nextOrder.includes(status.id)) nextOrder.push(status.id);
          }
          systemOrder.length = 0;
          systemOrder.push(...nextOrder);

          for (const status of harnesses) {
            if (pushedDuringBatch.has(status.id)) continue;
            const entry = entryFor(status.id);
            // A real hydrated snapshot (target_seq > 0) that arrived mid-batch wins over
            // the batch reply, unless it is only a pending cold-paint cache entry with no status.
            if (
              entry.targetSeq >
                Math.max(0, startTargetSeq.get(status.id) ?? -1) &&
              !(entry.status === null && entry.catalog.stale)
            ) {
              continue;
            }
            const prevStatus = entry.status;
            const binaryChanged = invalidateOptionsIfBinaryChanged(
              entry,
              prevStatus,
              status,
            );
            if (binaryChanged || !status.usable) {
              if (!status.usable) {
                entry.optionsVersion++;
                entry.optionsPromise = null;
              }
              entry.catalogFromSnapshot = false;
              entry.catalog = idleCatalog(status.version ?? null);
            }
            if (shouldClearUsage(prevStatus, status)) {
              entry.usage = null;
            }
            entry.status = status;
          }
          phase = "done";
          failure = null;
          complete = true;
          return true;
        },
        (reason: unknown) => {
          if (started !== request) return false;
          phase = "failed";
          failure = describeFailure(reason, "check the agents");
          complete = false;
          return false;
        },
      )
      .finally(() => {
        activeBatches.delete(pushedDuringBatch);
        if (reading?.promise === read) reading = undefined;
        if (forcing === read) forcing = undefined;
        if (started === request) publish();
      });

    if (force) forcing = read;
    else reading = { promise: read, readinessOnly };
    phase = "loading";
    failure = null;
    publish();
    return read;
  }

  async function refreshTarget(
    harnessId: string,
    accountId?: string,
    options?: { force?: boolean; withUsage?: boolean },
  ): Promise<HarnessTargetSnapshot> {
    const withUsage = options?.withUsage ?? false;
    const entry = entryFor(harnessId, accountId);
    entry.refreshCount++;
    if (withUsage) {
      entry.usageRefreshCount++;
      if (entry.usage) {
        entry.usage = { ...entry.usage, phase: "reading" };
      }
    }
    publish();

    let settled = false;
    try {
      if (client.refreshHarnessTarget) {
        const snapshot = await client.refreshHarnessTarget(harnessId, {
          ...(accountId && { accountId }),
          ...(options?.force !== undefined && { force: options.force }),
          ...(options?.withUsage !== undefined && {
            withUsage: options.withUsage,
          }),
        });
        settled = true;
        finishRefresh(entry, withUsage);
        const applied = applySnapshot(snapshot, { recordInActiveBatch: true });
        if (
          withUsage &&
          !client.onHarnessSnapshot &&
          applied.usage === null &&
          applied.status?.supports_usage &&
          applied.status.status === "ready"
        ) {
          entry.usage = completeUsage(
            null,
            null,
            entry.usageRefreshCount === 0 ? "done" : "reading",
          );
        }
        publish();
        return projectTarget(entry);
      }
      const ok = await refresh(options?.force ?? false);
      if (!ok) {
        throw new Error(
          failure?.sentence ?? "Could not refresh harness status.",
        );
      }
      settled = true;
      finishRefresh(entry, withUsage);
      publish();
      return projectTarget(entry);
    } finally {
      if (!settled) {
        finishRefresh(entry, withUsage);
        if (
          withUsage &&
          !client.onHarnessSnapshot &&
          entry.usageRefreshCount === 0 &&
          entry.usage === null &&
          entry.status?.supports_usage &&
          entry.status.status === "ready"
        ) {
          entry.usage = completeUsage(null, null, "done");
        }
        publish();
      }
    }
  }

  function ensureOptions(
    harnessId: string,
    accountId?: string,
    options?: { force?: boolean },
  ): Promise<HarnessOptions> {
    const force = options?.force ?? false;
    const entry = entryFor(harnessId, accountId);
    if (
      !force &&
      entry.catalog.options !== null &&
      !entry.catalog.stale &&
      !entry.catalog.error &&
      !entry.catalog.options.unavailable
    ) {
      return Promise.resolve(entry.catalog.options);
    }
    if (!force && entry.optionsPromise) {
      return entry.optionsPromise;
    }
    const token = ++entry.optionsVersion;
    entry.catalog = { ...entry.catalog, phase: "loading" };
    publish();

    const call = force
      ? client.harnessOptions(harnessId, accountId, true)
      : client.harnessOptions(harnessId, accountId);
    const pending = call.then(
      (found) => {
        if (entry.optionsVersion === token) {
          entry.catalogFromSnapshot = false;
          entry.catalog = {
            options: found,
            error: found.unavailable ?? null,
            stale: false,
            version: entry.status?.version ?? entry.catalog.version,
            phase: "done",
          };
          entry.optionsPromise = null;
          publish();
        }
        return found;
      },
      (reason: unknown) => {
        const message = describeFailure(reason, "list models").sentence;
        const fallback = unavailableOptions(harnessId, message);
        if (entry.optionsVersion === token) {
          entry.catalogFromSnapshot = false;
          entry.catalog = {
            options: fallback,
            error: message,
            stale: false,
            version: entry.status?.version ?? entry.catalog.version,
            phase: "done",
          };
          entry.optionsPromise = null;
          publish();
        }
        return fallback;
      },
    );
    entry.optionsPromise = pending;
    return pending;
  }

  function startHydration() {
    const epoch = ++hydrationEpoch;
    unsubscribePush = client.onHarnessSnapshot?.((snapshot) => {
      applySnapshot(snapshot, { recordInActiveBatch: true });
      publish();
    });
    void client.harnessSnapshots?.().then(
      (snapshots) => {
        if (epoch !== hydrationEpoch) return;
        for (const snapshot of snapshots) {
          applySnapshot(snapshot, { recordInActiveBatch: false });
        }
        if (snapshots.length > 0) publish();
      },
      () => {},
    );
  }

  function stopHydration() {
    hydrationEpoch++;
    unsubscribePush?.();
    unsubscribePush = undefined;
  }

  return {
    getChecks: () => checksSnapshot,
    getAccounts: () => accountsSnapshot,
    getTargets: () => targetsSnapshot,
    getUsages: () => usagesSnapshot,
    getTarget(harnessId: string, accountId?: string) {
      return targetsSnapshot.get(harnessTargetKey(harnessId, accountId));
    },
    trackAccounts(ids: readonly string[]) {
      const view = Symbol();
      views.set(view, ids);
      void track();
      return () => {
        views.delete(view);
        void track();
      };
    },
    subscribe(listener: () => void) {
      if (listeners.size === 0) {
        window.addEventListener("focus", onFocus);
        startHydration();
      }
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
        if (listeners.size === 0) {
          window.removeEventListener("focus", onFocus);
          stopHydration();
        }
      };
    },
    refresh,
    refreshTarget,
    ensureOptions,
  };
}

export type HarnessStore = ReturnType<typeof createHarnessStore>;

const stores = new WeakMap<ChatClient, HarnessStore>();

export function harnessStore(client: ChatClient): HarnessStore {
  let store = stores.get(client);
  if (!store) {
    store = createHarnessStore(client);
    stores.set(client, store);
  }
  return store;
}

registerHarnessStoreFactory(harnessStore);

export function useHarnessStore(): HarnessStore {
  return harnessStore(useChatClient());
}

export function useAgentChecks({
  readOnShow = true,
  checkSignInOnFocus = false,
}: { readOnShow?: boolean; checkSignInOnFocus?: boolean } = {}) {
  const client = useChatClient();
  const store = harnessStore(client);
  const checks = useSyncExternalStore(store.subscribe, store.getChecks);
  useEffect(() => {
    if (readOnShow || store.getChecks().phase === "idle") {
      void store.refresh();
    }
    const hasPushStream = Boolean(client.onHarnessSnapshot);
    if (hasPushStream && !checkSignInOnFocus) return;
    const onFocus = () => {
      if (!hasPushStream) {
        void store.refresh();
      } else if (needsSignIn(store.getChecks())) {
        // A person may have just signed in from a terminal.
        void store.refresh(false, true);
      }
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [checkSignInOnFocus, client, readOnShow, store]);
  return {
    checks,
    refresh: store.refresh,
    checkAgain: async () => {
      await store.refresh(true);
    },
  };
}

export function useTrackedCodexAccounts(ids: readonly string[]) {
  const client = useChatClient();
  const store = harnessStore(client);
  const accounts = useSyncExternalStore(store.subscribe, store.getAccounts);
  const tracked = [...new Set(ids)].sort().join(",");
  useEffect(() => {
    if (tracked) return store.trackAccounts(tracked.split(","));
  }, [store, tracked]);
  return accounts;
}

export function useHarnessTarget(
  harnessId: string | undefined,
  accountId?: string | null,
): HarnessTargetSnapshot | undefined {
  const store = useHarnessStore();
  const targets = useSyncExternalStore(store.subscribe, store.getTargets);
  return harnessId
    ? targets.get(harnessTargetKey(harnessId, accountId))
    : undefined;
}

export function useHarnessTargets(): ReadonlyMap<
  string,
  HarnessTargetSnapshot
> {
  const store = useHarnessStore();
  return useSyncExternalStore(store.subscribe, store.getTargets);
}

export function useHarnessOptions(
  harnessId: string | undefined,
  accountId?: string | null,
  options?: { enabled?: boolean; focusKey?: number },
): TargetCatalog | undefined {
  const enabled = options?.enabled ?? true;
  const focusKey = options?.focusKey ?? 0;
  const store = useHarnessStore();
  const target = useHarnessTarget(harnessId, accountId);
  const statusPath = target?.status?.path;
  const statusVersion = target?.status?.version;
  useEffect(() => {
    if (!enabled || !harnessId) return;
    void store.ensureOptions(harnessId, accountId ?? undefined);
  }, [
    store,
    harnessId,
    accountId,
    enabled,
    statusPath,
    statusVersion,
    focusKey,
  ]);
  return target?.catalog;
}

export function useHarnessUsage(
  agents: readonly HarnessStatus[],
  visible: boolean,
) {
  const client = useChatClient();
  const store = harnessStore(client);
  const targets = useSyncExternalStore(store.subscribe, store.getTargets);
  const usages = useSyncExternalStore(store.subscribe, store.getUsages);
  useEffect(() => {
    if (!visible || client.onHarnessSnapshot || !client.refreshHarnessTarget) {
      return;
    }
    for (const agent of agents) {
      if (
        agent.account_id ||
        !agent.supports_usage ||
        agent.status !== "ready"
      ) {
        continue;
      }
      const entry = store.getTarget(agent.id);
      if (!entry?.usage && !entry?.refreshing) {
        void store
          .refreshTarget(agent.id, undefined, { force: false, withUsage: true })
          .catch(() => undefined);
      }
    }
  }, [agents, client, store, visible]);
  const now = useUsageNow(usages);
  return {
    now,
    reading(agent: HarnessStatus) {
      return (
        targets.get(harnessTargetKey(agent.id, agent.account_id))?.usage ??
        undefined
      );
    },
  };
}

export function namedAccountAgent(
  id: string,
  profiles: ReadonlyMap<string, HarnessReadiness>,
) {
  const status = profiles.get(id)?.status;
  return status ? { ...status, account_id: id } : undefined;
}
