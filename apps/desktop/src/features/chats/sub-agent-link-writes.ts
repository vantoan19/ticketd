import type { ChatClient } from "@/features/chats/client";

export type LinkWriteRegistry = {
  generation: number;
  workspaceGeneration: number;
  chains: Map<string, Promise<void>>;
  seqs: Map<string, number>;
  lastLocalCommitted: Map<string, boolean>;
  pendingPresent: Map<string, boolean>;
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
