import { useEffect, useSyncExternalStore } from "react";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  useChatClient,
  type ChatClient,
  type HarnessStatus,
  type HarnessReadiness,
} from "@/features/chats/client";

export type AgentChecks = {
  harnesses: HarnessStatus[];
  forcing: boolean;
  complete: boolean;
} & (
  | { phase: "idle" | "loading" | "done" }
  | { phase: "failed"; failure: FailureDescription }
);

const needsSignIn = ({ harnesses }: AgentChecks) =>
  harnesses.some(({ status }) => status === "not_signed_in");

function checksStore(client: ChatClient) {
  let snapshot: AgentChecks = {
    phase: "idle",
    harnesses: [],
    forcing: false,
    complete: false,
  };
  let reading:
    { promise: Promise<boolean>; readinessOnly: boolean } | undefined;
  let forcing: Promise<boolean> | undefined;
  let signInRecheck: Promise<boolean> | undefined;
  let unlisten: (() => void) | undefined;
  let accountSnapshot: ReadonlyMap<string, HarnessReadiness> = new Map();
  const views = new Map<symbol, readonly string[]>();
  let tracking = false;
  let sent = "";
  let trackingUncertain = false;
  let request = 0;
  let event = 0;
  const updatedAt = new Map<string, number>();
  const invalidated = new Set<string>();
  const invalidatedAccounts = new Set<string>();
  const listeners = new Set<() => void>();
  const publish = (next: AgentChecks) => {
    snapshot = next;
    listeners.forEach((notify) => notify());
  };
  const refresh = (force = false, readinessOnly = false): Promise<boolean> => {
    void track();
    if (forcing && readinessOnly) {
      signInRecheck ??= forcing.then(() => {
        signInRecheck = undefined;
        return needsSignIn(snapshot) && refresh(false, true);
      });
      return signInRecheck;
    }
    const pending =
      forcing ??
      (force || (readinessOnly && !reading?.readinessOnly)
        ? undefined
        : reading?.promise);
    if (pending) return pending;
    const started = ++request;
    const seen = event;
    const batch = readinessOnly
      ? client.harnesses(false, true)
      : client.harnesses(force);
    const read = batch
      .then(
        (harnesses) => {
          if (started !== request) return false;
          // A push sent after this request began may already have replaced or
          // invalidated one of the batch's results.
          const current = new Map(
            snapshot.harnesses.map((status) => [status.id, status]),
          );
          const merged = harnesses.flatMap((status) => {
            if ((updatedAt.get(status.id) ?? 0) <= seen) return [status];
            const pushed = current.get(status.id);
            return pushed ? [pushed] : [];
          });
          for (const status of current.values()) {
            if (
              (updatedAt.get(status.id) ?? 0) > seen &&
              !harnesses.some((row) => row.id === status.id)
            )
              merged.push(status);
          }
          publish({
            phase: invalidated.size ? "loading" : "done",
            harnesses: merged,
            complete: true,
            forcing: false,
          });
          return true;
        },
        (reason: unknown) => {
          if (started !== request) return false;
          publish({
            phase: "failed",
            failure: describeFailure(reason, "check the agents"),
            complete: false,
            harnesses: snapshot.harnesses,
            forcing: false,
          });
          return false;
        },
      )
      .finally(() => {
        if (reading?.promise === read) reading = undefined;
        if (forcing === read) forcing = undefined;
      });
    if (force) forcing = read;
    else reading = { promise: read, readinessOnly };
    publish({
      phase: "loading",
      complete: snapshot.complete,
      harnesses: snapshot.harnesses,
      forcing: force,
    });
    return read;
  };
  function receiveAccount(update: HarnessReadiness) {
    const id = update.account_id;
    if (!id) return;
    if (update.status) invalidatedAccounts.delete(id);
    accountSnapshot = new Map(accountSnapshot).set(id, update);
    listeners.forEach((notify) => notify());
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
        const before = accountSnapshot;
        try {
          const results = await client.trackCodexAccounts(ids);
          sent = next;
          trackingUncertain = false;
          failed = undefined;
          for (const update of results) {
            const id = update.account_id;
            if (id && before.get(id) === accountSnapshot.get(id))
              receiveAccount(update);
          }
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
  return {
    getSnapshot: () => snapshot,
    getAccounts: () => accountSnapshot,
    isInvalidated(harnessId: string, accountId?: string) {
      return accountId
        ? invalidatedAccounts.has(accountId)
        : invalidated.has(harnessId);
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
      if (listeners.size === 0) window.addEventListener("focus", onFocus);
      listeners.add(listener);
      unlisten ??= client.onHarnessReadiness?.((update) => {
        const { harness_id, status, account_id } = update;
        if (account_id) {
          // Tracking can return an unchecked account. A null push invalidates it.
          if (!status) invalidatedAccounts.add(account_id);
          receiveAccount(update);
          return;
        }
        updatedAt.set(harness_id, ++event);
        if (status) invalidated.delete(harness_id);
        else invalidated.add(harness_id);
        const harnesses = [...snapshot.harnesses];
        const index = harnesses.findIndex((row) => row.id === harness_id);
        if (index >= 0) harnesses.splice(index, 1, ...(status ? [status] : []));
        else if (status) harnesses.push(status);
        publish({
          phase: reading || forcing || invalidated.size ? "loading" : "done",
          harnesses,
          complete: snapshot.complete,
          forcing: Boolean(forcing),
        });
      });
      return () => {
        listeners.delete(listener);
        if (listeners.size === 0) {
          window.removeEventListener("focus", onFocus);
          unlisten?.();
          unlisten = undefined;
        }
      };
    },
    refresh,
  };
}

const stores = new WeakMap<ChatClient, ReturnType<typeof checksStore>>();

export function agentChecksStore(client: ChatClient) {
  let store = stores.get(client);
  if (!store) {
    store = checksStore(client);
    stores.set(client, store);
  }
  return store;
}

export function useAgentChecks({
  readOnShow = true,
  checkSignInOnFocus = false,
}: { readOnShow?: boolean; checkSignInOnFocus?: boolean } = {}) {
  const client = useChatClient();
  const store = agentChecksStore(client);
  const checks = useSyncExternalStore(store.subscribe, store.getSnapshot);
  useEffect(() => {
    if (readOnShow || store.getSnapshot().phase === "idle")
      void store.refresh();
    if (client.onHarnessReadiness && !checkSignInOnFocus) return;
    const onFocus = () => {
      if (!client.onHarnessReadiness) {
        void store.refresh();
      } else if (needsSignIn(store.getSnapshot())) {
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
    isInvalidated: store.isInvalidated,
    checkAgain: async () => {
      await store.refresh(true);
    },
  };
}

export function useTrackedCodexAccounts(ids: readonly string[]) {
  const client = useChatClient();
  const store = agentChecksStore(client);
  const accounts = useSyncExternalStore(store.subscribe, store.getAccounts);
  const tracked = [...new Set(ids)].sort().join(",");
  useEffect(() => {
    if (tracked) return store.trackAccounts(tracked.split(","));
  }, [store, tracked]);
  return accounts;
}

export function namedAccountAgent(
  id: string,
  profiles: ReadonlyMap<string, HarnessReadiness>,
) {
  const status = profiles.get(id)?.status;
  return status ? { ...status, account_id: id } : undefined;
}
