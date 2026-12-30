import { useEffect, useSyncExternalStore } from "react";
import type { ChatClient } from "@/features/chats/client";
import type {
  AgentChecks,
  HarnessStore,
  HarnessTargetSnapshot,
} from "@/features/chats/harness-store";

export const USAGE_FRESH_MS = 3 * 60_000;
export const USAGE_EXPIRY_MS = 15 * 60_000;

export function harnessTargetKey(
  harnessId: string,
  accountId?: string | null,
): string {
  return accountId ? `${harnessId}:${accountId}` : harnessId;
}

type HarnessStoreFactory = (client: ChatClient) => HarnessStore;

let factory: HarnessStoreFactory | null = null;
let loading: Promise<HarnessStoreFactory> | null = null;
const factoryListeners = new Set<() => void>();

export function registerHarnessStoreFactory(next: HarnessStoreFactory): void {
  if (factory === next) return;
  factory = next;
  for (const listener of factoryListeners) listener();
}

export function getLoadedHarnessStore(client: ChatClient): HarnessStore | null {
  return factory ? factory(client) : null;
}

export function loadHarnessStore(): Promise<HarnessStoreFactory> {
  if (factory) return Promise.resolve(factory);
  if (!loading) {
    loading = import("./harness-store-entry")
      .then((module) => {
        registerHarnessStoreFactory(module.harnessStore);
        return module.harnessStore;
      })
      .catch((error: unknown) => {
        loading = null;
        throw error;
      });
  }
  return loading;
}

const EMPTY_CHECKS: AgentChecks = {
  phase: "idle",
  harnesses: [],
  forcing: false,
  complete: false,
};

const EMPTY_TARGETS: ReadonlyMap<string, HarnessTargetSnapshot> = new Map();

function subscribeNoop(): () => void {
  return () => {};
}

function getEmptyChecks(): AgentChecks {
  return EMPTY_CHECKS;
}

function getEmptyTargets(): ReadonlyMap<string, HarnessTargetSnapshot> {
  return EMPTY_TARGETS;
}

function subscribeFactory(listener: () => void): () => void {
  factoryListeners.add(listener);
  return () => {
    factoryListeners.delete(listener);
  };
}

function getFactory(): HarnessStoreFactory | null {
  return factory;
}

/**
 * Reads agent checks and target snapshots without statically importing the full
 * harness store into the initial boot bundle. Once the store loads, attaches
 * directly to it and mirrors `useAgentChecks({ readOnShow: false })`.
 */
export function useLazyHarnessSummary(client: ChatClient): {
  checks: AgentChecks;
  targets: ReadonlyMap<string, HarnessTargetSnapshot>;
} {
  const loadedFactory = useSyncExternalStore(
    subscribeFactory,
    getFactory,
    getFactory,
  );
  const store = loadedFactory ? loadedFactory(client) : null;

  useEffect(() => {
    if (!store) {
      void loadHarnessStore().catch(() => {});
      return;
    }
    if (store.getChecks().phase === "idle") {
      void store.refresh();
    }
    if (client.onHarnessSnapshot) return;
    const onFocus = () => {
      void store.refresh();
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [client, store]);

  const checks = useSyncExternalStore(
    store ? store.subscribe : subscribeNoop,
    store ? store.getChecks : getEmptyChecks,
    getEmptyChecks,
  );
  const targets = useSyncExternalStore(
    store ? store.subscribe : subscribeNoop,
    store ? store.getTargets : getEmptyTargets,
    getEmptyTargets,
  );

  return { checks, targets };
}
