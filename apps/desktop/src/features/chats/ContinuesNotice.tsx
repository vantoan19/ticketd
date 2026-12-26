/** The one line that says Send will start a new Chat. */
import { useAgentChat } from "@/features/chats/agent-chat-context";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import type { AgentChoice } from "@/features/chats/recipient";
import "./agent-chat.css";

export function ContinuesNotice({ agent }: { agent: AgentChoice }) {
  const harness = useAgentChat().agents?.get(agent.id)?.runs_with.harness;
  const app = useHarnessCatalog().find((entry) => entry.id === harness)?.name;
  return (
    <p className="agent-continues" role="status">
      {agent.name} uses {app ?? "another Chat app"}. Sending starts a new Chat
      that continues this one.
    </p>
  );
}
