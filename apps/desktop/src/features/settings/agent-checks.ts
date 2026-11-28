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

/**
 * What the agents' sign-in checks last found. `harnesses` keeps the last
 * answer while the next one is read, so a row never blinks back to a skeleton.
 */
export type AgentChecks =
  | { phase: "idle"; harnesses: readonly HarnessStatus[] }
  | { phase: "loading"; harnesses: readonly HarnessStatus[] }
  | { phase: "done"; harnesses: readonly HarnessStatus[] }
  | {
      phase: "failed";
      failure: FailureDescription;
      harnesses: readonly HarnessStatus[];
    };

const NONE: readonly HarnessStatus[] = [];

/**
 * The one place the agents' sign-in checks run.
 * The Agents page, an opened agent and the sidebar's setup dot all read it,
 * so one check answers all three.
 */
function checksStore(client: ChatClient) {
  let snapshot: AgentChecks = { phase: "idle", harnesses: NONE };
  let reading: Promise<void> | null = null;
  const listeners = new Set<() => void>();
  const publish = (next: AgentChecks) => {
    snapshot = next;
    listeners.forEach((notify) => notify());
  };
  return {
    getSnapshot: () => snapshot,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
    /**
     * Checks every agent again. Asked while a check is already running (the
     * sidebar and the page both ask as Settings opens), it joins that check:
     * starting an agent's own program twice at once answers nothing new.
     */
    refresh(): Promise<void> {
      if (reading) return reading;
      publish({ phase: "loading", harnesses: snapshot.harnesses });
      const read: Promise<void> = client
        .harnesses()
        .then(
          (harnesses) => {
            publish({ phase: "done", harnesses });
          },
          (reason: unknown) => {
            publish({
              phase: "failed",
              failure: describeFailure(reason, "check the agents"),
              harnesses: snapshot.harnesses,
            });
          },
        )
        .finally(() => {
          reading = null;
        });
      reading = read;
      return read;
    },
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

/**
 * Reads sign-in when the page shows and again whenever the window regains focus, as a
 * person fixes a sign-in in a terminal and comes back.
 */
export function useAgentChecks({
  readOnShow = true,
}: { readOnShow?: boolean } = {}) {
  const client = useChatClient();
  const store = agentChecksStore(client);
  const checks = useSyncExternalStore(store.subscribe, store.getSnapshot);
  useEffect(() => {
    if (readOnShow || store.getSnapshot().phase === "idle")
      void store.refresh();
    const onFocus = () => void store.refresh();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [readOnShow, store]);
  return { checks, checkAgain: () => void store.refresh() };
}
