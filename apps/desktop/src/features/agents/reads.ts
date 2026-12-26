/** The reads every Agent surface shares: the sidebar, the pages and the pickers. */
import { agentsClient } from "@/features/agents/client";
import { proposalsClient } from "@/features/agents/proposals-client";
import { automationsClient } from "@/features/automations/client";
import { agentWork } from "@/lib/api/agent-work";
import { read } from "@/lib/workspace-reads";

export const agentsRead = read({
  key: "agents",
  call: () => agentsClient.list(),
  failure: "list the Agents",
});

/** Changes an Agent suggested to a profile, waiting for the person. */
export const proposalsRead = read({
  key: "agent-proposals",
  call: () => proposalsClient.list(),
  failure: "list the suggestions",
});

/** The Chats each saved Agent has on this computer. */
export const agentChatsRead = read({
  key: "agent-chats",
  call: () => agentsClient.chats(),
  failure: "list the Agents’ Chats",
});

/** What Agents were asked from discussions, newest first. */
export const agentWorkRead = read({
  key: "agent-work",
  call: () => agentWork.list(),
  failure: "list what the Agents were asked",
});

/** Automations, to name the ones that run an Agent and when. */
export const agentAutomationsRead = read({
  key: "agent-automations",
  call: () => automationsClient.automations(),
  failure: "list the Automations",
});

export const agentHomeRead = read({
  key: "agent-home",
  call: (id: string) => agentsClient.home(id),
  failure: "open the Agent’s Chat",
});
