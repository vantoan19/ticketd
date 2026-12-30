/** Boot-only Agent reads shared by the sidebar and ticket workspace. */
import { agentsClient } from "@/features/agents/client";
import type { AgentWork } from "@/lib/api/agent-work";
import { read } from "@/lib/workspace-reads";

export const agentsRead = read({
  key: "agents",
  call: () => agentsClient.list(),
  failure: "list the Agents",
});

/** The Chats each saved Agent has on this computer. */
export const agentChatsRead = read({
  key: "agent-chats",
  call: () => agentsClient.chats(),
  failure: "list the Agents’ Chats",
});

/** What Agents were asked from discussions, newest first. */
export const agentWorkRead = read<null, AgentWork[]>({
  key: "agent-work",
  call: async () =>
    (await import("@/lib/api/agent-work-entry")).agentWork.list(),
  failure: "list what the Agents were asked",
});
