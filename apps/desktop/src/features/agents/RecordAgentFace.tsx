import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useRead } from "@/lib/workspace-reads";
import { AgentFace } from "./AgentFace";
import { agentsRead } from "./reads";

/** An authored record carries an ID so a rename or a shared name never changes who wrote it. */
export function RecordAgentFace({ id }: { id: string }) {
  const agents = useRead(agentsRead, null).value;
  const agent = agents?.find((candidate) => candidate.id === id);
  return agent ? (
    <AgentFace agent={agent} size={18} />
  ) : (
    <DesktopIcon name="Bot" size={14} />
  );
}
