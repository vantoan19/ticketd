import type { ComposerControls } from "@/features/chats/model";

/** A saved Agent the composer can address. Harness sub-agents are never offered. */
export type AgentChoice = { id: string; name: string; handle: string };

export function matchingAgents(agents: AgentChoice[], query: string) {
  const wanted = query.toLowerCase();
  return agents.filter(
    (agent) =>
      agent.handle.toLowerCase().includes(wanted) ||
      agent.name.toLowerCase().includes(wanted),
  );
}

/**
 * What the composer may do with a message for `recipient` (null is the Chat's
 * own Harness) while a turn answers `turnRecipient`. A missing Agent is never
 * replaced by another, and a Turn takes Steer only from its own recipient.
 */
export function addressedControls(
  controls: ComposerControls,
  recipient: string | null,
  turnRecipient: string | null | undefined,
  available: boolean,
): ComposerControls {
  if (!available)
    return {
      ...controls,
      enabled: false,
      ...(controls.queues !== undefined && { queues: false }),
      ...(controls.steers !== undefined && { steers: false }),
    };
  if (turnRecipient === undefined || turnRecipient === recipient)
    return controls;
  return {
    ...controls,
    ...(controls.steers !== undefined && { steers: false }),
  };
}
