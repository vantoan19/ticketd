import { createContext, useContext, type ReactNode } from "react";
import type { Agent } from "@/features/agents/client";
import type { Advice } from "@/lib/api/advice";
import type { MessageReferences } from "@/lib/api/agent-work";

export type HomeAgent = Pick<Agent, "id" | "name" | "avatar">;

/** What the parts of an Agent's Chat read about its Agents. Empty elsewhere. */
export type AgentChat = {
  agents?: ReadonlyMap<string, Agent> | undefined;
  /** Set in an Agent's Home Chat, whose words need no "To". */
  homeAgent?: HomeAgent | undefined;
  /**
   * What the plus of a new Home Chat offers beside files. `handoff` is called
   * before a choice that opens its own popover, which then keeps the focus.
   */
  homeMenu?: ((handoff: () => void) => ReactNode) | undefined;
  /** What each addressed message supplied, by message ID. */
  references?: ReadonlyMap<string, MessageReferences> | undefined;
  /** What was asked of other Agents, by the first item of the answer. */
  adviceByAnswer?: ReadonlyMap<string, Advice[]> | undefined;
  /** The answer was cut off, not stopped by the person. */
  cutOff?: boolean | undefined;
  /** The Chat answers a discussion on a record. */
  discussion?: boolean | undefined;
  /** The discussion it answers, for the words its messages quote. */
  discussionId?: string | undefined;
  /** Where the newest answer's results row reads and leads. */
  results?:
    | {
        discussionId: string;
        answerId: string;
        open: () => void;
        openTicket?: ((reference: string) => void) | undefined;
      }
    | undefined;
  /** What stands where the composer was, while the Chat waits on the person. */
  paused?: string | undefined;
  /** Where the composer draws its Context in a discussion's Chat. */
  contextSlot?: HTMLElement | null | undefined;
  setContextSlot?: ((slot: HTMLElement | null) => void) | undefined;
  /** Reads the advice again after the person acted on it. */
  onAdviceChange?: (() => void) | undefined;
};

export const AgentChatContext = createContext<AgentChat>({});

export function useAgentChat() {
  return useContext(AgentChatContext);
}

/** The saved profile of an Agent a Chat names, with what stands in until it is read. */
export function useAgentProfile(agent: { id: string; name: string }) {
  const saved = useAgentChat().agents?.get(agent.id);
  return {
    id: agent.id,
    name: saved?.name ?? agent.name,
    handle: saved?.handle,
    description: saved?.description,
    avatar: saved?.avatar ?? "",
  };
}
