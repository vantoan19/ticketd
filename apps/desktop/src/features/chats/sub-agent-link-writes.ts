import type { ChatClient } from "@/features/chats/client";

export type LinkWriteRegistry = {
  generation: number;
  workspaceGeneration: number;
  chains: Map<string, Promise<void>>;
  seqs: Map<string, number>;
  lastLocalCommitted: Map<string, boolean>;
  pendingPresent: Map<string, boolean>;
  onReconcile: Set<() => void>;
};

const linkWriteRegistries = new WeakMap<ChatClient, LinkWriteRegistry>();

/** Per-client serialized write state for sub-agent Ticket links and Workspace invalidation. */
export function getLinkWriteRegistry(client: ChatClient): LinkWriteRegistry {
  let registry = linkWriteRegistries.get(client);
  if (!registry) {
    registry = {
      generation: 0,
      workspaceGeneration: 0,
      chains: new Map(),
      seqs: new Map(),
      lastLocalCommitted: new Map(),
      pendingPresent: new Map(),
      onReconcile: new Set(),
    };
    linkWriteRegistries.set(client, registry);
  }
  return registry;
}

/** Discard queued sub-agent link writes when the Workspace is replaced. */
export function discardSubAgentLinkWrites(client: ChatClient) {
  const registry = linkWriteRegistries.get(client);
  if (!registry) return;
  registry.generation += 1;
  registry.chains.clear();
  registry.seqs.clear();
  registry.lastLocalCommitted.clear();
  registry.pendingPresent.clear();
}

/** Advance and invalidate queued link writes when the provider's Workspace generation changes. */
export function syncSubAgentLinkWorkspaceGeneration(
  client: ChatClient,
  workspaceGeneration: number,
) {
  const registry = getLinkWriteRegistry(client);
  if (registry.workspaceGeneration === workspaceGeneration) return;
  registry.workspaceGeneration = workspaceGeneration;
  discardSubAgentLinkWrites(client);
}

/** Subscribe a mounted link strip to reconcile optimistic overlays after a drain. */
export function subscribeSubAgentLinkReconcile(
  client: ChatClient,
  listener: () => void,
): () => void {
  const registry = getLinkWriteRegistry(client);
  registry.onReconcile.add(listener);
  return () => {
    registry.onReconcile.delete(listener);
  };
}

/**
 * Cancel queued sub-agent link writes and wait for any already-dispatched
 * link write to settle before the Workspace file is replaced.
 */
export async function drainSubAgentLinkWrites(
  client: ChatClient,
): Promise<void> {
  let drained = false;
  for (;;) {
    const registry = linkWriteRegistries.get(client);
    if (!registry || registry.chains.size === 0) {
      if (registry) discardSubAgentLinkWrites(client);
      if (drained && registry) {
        for (const listener of Array.from(registry.onReconcile)) {
          listener();
        }
      }
      return;
    }
    drained = true;
    const inFlight = Array.from(registry.chains.values());
    discardSubAgentLinkWrites(client);
    await Promise.allSettled(inFlight);
  }
}
