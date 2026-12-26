import type { LinkRef } from "@/features/chats/client";
import type { ComposerControls } from "@/features/chats/model";
import type { ContextSection } from "@/lib/api/agent-requests";

/** A saved Agent the composer can address. Harness sub-agents are never offered. */
export type AgentChoice = { id: string; name: string; handle: string };

/** What a Chat's composer can address, and which saved inputs were for whom. */
export type ChatAgents = {
  choices: AgentChoice[];
  inputs: { message_id: string; agent_id: string; agent_name: string }[];
  /** Agents on another Chat app, asked in a new Chat that continues this one. */
  elsewhere?: (AgentChoice & { reason: string })[] | undefined;
  /** Who answers words with no recipient; null in an ordinary Chat. */
  answering?: AgentChoice | null | undefined;
  /** Saved inputs that leave context out. */
  skipped?: { message_id: string; excluded: string[] }[] | undefined;
  /** The Chat this one continues. */
  follows?: FollowedChat | null | undefined;
  /** Chats that continue this one. */
  followed_by?: FollowedChat[] | undefined;
};

/**
 * The Agent a Chat is with, when it is with one. Agents that share a Chat share
 * its session and so its settings: none of them is named alone.
 */
export function onlyAgent(agents: ChatAgents | undefined) {
  const asked = new Set(agents?.inputs.map((input) => input.agent_id));
  if (agents?.answering) asked.add(agents.answering.id);
  return asked.size === 1 ? agents?.answering?.name : undefined;
}

export type FollowedChat = {
  chat_id: string;
  title: string;
  agent_name: string;
};

/** What a composer shows of the context its next message would be given. */
export type ComposerContext = {
  /** Who answers with no recipient chosen; null is the Chat's own Harness. */
  answering: AgentChoice | null;
  load: (
    recipient: string | undefined,
    text: string,
    links: LinkRef[],
    /** The message would start a new Chat that continues this one. */
    continues?: boolean,
  ) => Promise<ContextSection[]>;
};

/** Where a previewed message would go: a Chat, or a Home Chat not created yet. */
export type ContextAsk = {
  chatId?: string;
  home?: {
    agent_id: string;
    harness_id: string;
    folder: string | null;
    worktree_id?: string;
  };
  recipient?: string;
  /** Send would start a new Chat that continues `chatId`. */
  continues?: boolean;
  text: string;
  links: LinkRef[];
};

/** Who each addressed input was for, by message ID. */
export function recipientsByMessage(agents: ChatAgents | undefined) {
  return new Map(
    agents?.inputs.map((input) => [
      input.message_id,
      { id: input.agent_id, name: input.agent_name },
    ]),
  );
}

/**
 * {@link recipientsByMessage} carried on to the items that answered each message,
 * so a reply names who gave it. A Turn nobody sent a message for names nobody.
 */
export function addressedItems(
  items: readonly { id: string; kind: string; origin?: unknown }[],
  byMessage: ReadonlyMap<string, { id: string; name: string }>,
) {
  const addressed = new Map(byMessage);
  let asked: { id: string; name: string } | undefined;
  for (const item of items) {
    if (item.kind === "user") asked = byMessage.get(item.id);
    else if (item.kind === "turn" && item.origin) asked = undefined;
    else if (asked) addressed.set(item.id, asked);
  }
  return addressed;
}

export function matchingAgents<Choice extends AgentChoice>(
  agents: Choice[],
  query: string,
) {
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
