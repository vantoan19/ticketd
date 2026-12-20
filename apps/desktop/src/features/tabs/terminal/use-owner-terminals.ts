import { useCallback, useEffect, useState } from "react";
import {
  useTerminalClient,
  type MainObjectOwner,
  type TerminalClient,
  type TerminalInfo,
} from "@/lib/api/terminal";

function ownerKey(owner: MainObjectOwner): string {
  return `${owner.kind}:${owner.id}`;
}

const listenersByOwner = new Map<string, Set<() => void>>();
const anyOwnerListeners = new Set<(owner: MainObjectOwner) => void>();

/** Notifies hooks tracking an owner's live terminals (spawn, exit, restart, hide, close). */
export function notifyOwnerTerminalsChanged(owner: MainObjectOwner): void {
  const key = ownerKey(owner);
  const listeners = listenersByOwner.get(key);
  if (listeners) {
    for (const listener of listeners) {
      listener();
    }
  }
  for (const listener of anyOwnerListeners) {
    listener(owner);
  }
}

/** Subscribes to terminal lifecycle changes across all main-object owners. */
export function subscribeAnyOwnerTerminals(
  listener: (owner: MainObjectOwner) => void,
): () => void {
  anyOwnerListeners.add(listener);
  return () => {
    anyOwnerListeners.delete(listener);
  };
}

function subscribeOwnerTerminals(
  owner: MainObjectOwner,
  listener: () => void,
): () => void {
  const key = ownerKey(owner);
  let set = listenersByOwner.get(key);
  if (!set) {
    set = new Set();
    listenersByOwner.set(key, set);
  }
  set.add(listener);
  return () => {
    set.delete(listener);
    if (set.size === 0) {
      listenersByOwner.delete(key);
    }
  };
}

/**
 * Tracks live terminals owned by one Main object (`chat`, `ticket`, or `plan`)
 * so headers can show the 6px `--teal` running indicator even when the Tabs panel
 * is closed or after returning to the page.
 */
export function useOwnerTerminals(
  owner: MainObjectOwner,
  enabled = true,
  clientOverride?: TerminalClient,
): {
  terminals: readonly TerminalInfo[];
  runningCount: number;
  refresh: () => void;
} {
  const contextClient = useTerminalClient();
  const client = clientOverride ?? contextClient;
  const [terminals, setTerminals] = useState<readonly TerminalInfo[]>([]);
  const [revision, setRevision] = useState(0);

  const ownerKind = owner.kind;
  const ownerId = owner.id;

  const refresh = useCallback(() => {
    setRevision((current) => current + 1);
  }, []);

  useEffect(() => {
    if (!enabled) return;
    return subscribeOwnerTerminals({ kind: ownerKind, id: ownerId }, refresh);
  }, [enabled, ownerKind, ownerId, refresh]);

  useEffect(() => {
    if (!enabled) return;
    let active = true;
    void client.list({ kind: ownerKind, id: ownerId }).then(
      (items) => {
        if (active) setTerminals(Array.isArray(items) ? items : []);
      },
      () => {
        if (active) setTerminals([]);
      },
    );
    return () => {
      active = false;
    };
  }, [client, enabled, ownerKind, ownerId, revision]);

  const visibleTerminals = enabled ? terminals : [];
  const runningCount = visibleTerminals.reduce(
    (count, item) => count + (item.status.kind === "running" ? 1 : 0),
    0,
  );

  return { terminals: visibleTerminals, runningCount, refresh };
}
