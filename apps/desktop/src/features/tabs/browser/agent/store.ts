/**
 * The one list of agents' browsers, filled by the desktop's event. It is small
 * enough to sit beside the Chat list; the client behind it loads on first use.
 */
import { createContext, useContext, useSyncExternalStore } from "react";
import type {
  AgentBrowser,
  AgentBrowserClient,
} from "@/lib/api/agent-browsers";

/** A test's own client; the app gives none. */
export const AgentBrowserClientContext =
  createContext<AgentBrowserClient | null>(null);

/** The wide Tabs view of the panel that a tab is in; null where it has none to offer. */
export const WideTabsContext = createContext<{
  wide: boolean;
  toggle: () => void;
} | null>(null);

const NONE: readonly AgentBrowser[] = [];
const APP = {};

type Store = {
  list: readonly AgentBrowser[];
  subscribe: (listener: () => void) => () => void;
};

const stores = new WeakMap<object, Store>();

export function loadAgentBrowserClient(
  given: AgentBrowserClient | null,
): Promise<AgentBrowserClient> {
  return given
    ? Promise.resolve(given)
    : import("@/lib/api/agent-browsers").then((m) => m.agentBrowserClient);
}

function createStore(given: AgentBrowserClient | null): Store {
  const listeners = new Set<() => void>();
  let started = false;
  const store: Store = {
    list: NONE,
    subscribe(listener) {
      listeners.add(listener);
      if (!started) {
        started = true;
        void start();
      }
      return () => listeners.delete(listener);
    },
  };
  function publish(list: readonly AgentBrowser[]) {
    store.list = list;
    for (const listener of listeners) listener();
  }
  async function start() {
    try {
      const client = await loadAgentBrowserClient(given);
      let told = false;
      await client.listen((list) => {
        told = true;
        publish(list);
      });
      const list = await client.list();
      // An event that came meanwhile is newer than this answer.
      if (!told) publish(list);
    } catch {
      // Outside the desktop, or a desktop that cannot say: no browsers.
    }
  }
  return store;
}

const all = (list: readonly AgentBrowser[]) => list;

export function useAgentBrowsers(): readonly AgentBrowser[] {
  return useSelectedAgentBrowsers(all);
}

/** Renders again only when what `select` returns changes. */
export function useSelectedAgentBrowsers<T>(
  select: (list: readonly AgentBrowser[]) => T,
): T {
  const given = useContext(AgentBrowserClientContext);
  let store = stores.get(given ?? APP);
  if (!store) {
    store = createStore(given);
    stores.set(given ?? APP, store);
  }
  return useSyncExternalStore(store.subscribe, () => select(store.list));
}

export const isEnded = (browser: AgentBrowser) =>
  typeof browser.stage === "object";
