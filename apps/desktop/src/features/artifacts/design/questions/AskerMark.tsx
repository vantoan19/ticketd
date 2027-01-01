/** The mark of the one who asks: the harness's, or the Agent's face. */
import { AgentFace } from "@/features/agents/AgentFace";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useAgents } from "@/features/discussions/use-agents";

export function AskerMark({ name }: { name: string }) {
  const agents = useAgents();
  const harness = useHarnessCatalog().find(
    (each) => each.name === name || each.editing_agent_aliases.includes(name),
  );
  if (harness)
    return <HarnessMark harness={harness.id} name={name} decorative />;
  return (
    <AgentFace
      agent={
        agents?.find((each) => each.name === name) ?? { id: name, avatar: "" }
      }
      size={18}
    />
  );
}
