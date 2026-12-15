import { useEffect, useSyncExternalStore } from "react";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  useChatClient,
  type ChatClient,
  type HarnessStatus,
} from "@/features/chats/client";

export type AgentChecks = {
  harnesses: HarnessStatus[];
  forcing: boolean;
} & (
  | { phase: "idle" | "loading" | "done" }
  | { phase: "failed"; failure: FailureDescription }
);

function checksStore(client: ChatClient) {
  let snapshot: AgentChecks = { phase: "idle", harnesses: [], forcing: false };
  let reading: Promise<void> | undefined;
  let forcing: Promise<void> | undefined;
  let unlisten: (() => void) | undefined;
  let request = 0;
  let event = 0;
  const updatedAt = new Map<string, number>();
  const invalidated = new Set<string>();
  const listeners = new Set<() => void>();
  const publish = (next: AgentChecks) => {
    snapshot = next;
    listeners.forEach((notify) => notify());
  };
  const refresh = (force = false): Promise<void> => {
    const pending = forcing ?? (force ? undefined : reading);
    if (pending) return pending;
    const started = ++request;
    const seen = event;
    const read = client
      .harnesses(force)
      .then(
        (harnesses) => {
          if (started !== request) return;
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
            forcing: false,
          });
        },
        (reason: unknown) => {
          if (started !== request) return;
          publish({
            phase: "failed",
            failure: describeFailure(reason, "check the agents"),
            harnesses: snapshot.harnesses,
            forcing: false,
          });
        },
      )
      .finally(() => {
        if (reading === read) reading = undefined;
        if (forcing === read) forcing = undefined;
      });
    if (force) forcing = read;
    else reading = read;
    publish({
      phase: "loading",
      harnesses: snapshot.harnesses,
      forcing: force,
    });
    return read;
  };
  return {
    getSnapshot: () => snapshot,
    subscribe(listener: () => void) {
      listeners.add(listener);
      unlisten ??= client.onHarnessReadiness?.(({ harness_id, status }) => {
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
          forcing: Boolean(forcing),
        });
      });
      return () => {
        listeners.delete(listener);
        if (listeners.size === 0) {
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
}: { readOnShow?: boolean } = {}) {
  const client = useChatClient();
  const store = agentChecksStore(client);
  const checks = useSyncExternalStore(store.subscribe, store.getSnapshot);
  useEffect(() => {
    if (readOnShow || store.getSnapshot().phase === "idle")
      void store.refresh();
    // The native scheduler already observes desktop focus.
    if (client.onHarnessReadiness) return;
    const onFocus = () => void store.refresh();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [client, readOnShow, store]);
  return {
    checks,
    refresh: store.refresh,
    checkAgain: () => store.refresh(true),
  };
}
