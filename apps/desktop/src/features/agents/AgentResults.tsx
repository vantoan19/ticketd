import {
  CommandGroup,
  CommandItem,
  CommandMatch,
  CommandShortcut,
} from "@/components/ui/command";
import { AgentFace } from "@/features/agents/AgentFace";
import { agentsRead } from "@/features/agents/reads";
import { useRead } from "@/lib/workspace-reads";

const SHOWN = 5;

/** Saved Agents whose name or handle matches, each opening the Agent's Chat. */
export function AgentResults({
  query,
  onOpen,
}: {
  query: string;
  onOpen: (agentId: string) => void;
}) {
  const agents = useRead(agentsRead, null).value ?? [];
  const words = query.trim().toLowerCase().replace(/^@/, "");
  const found = agents
    .filter((agent) =>
      `${agent.name} ${agent.handle}`.toLowerCase().includes(words),
    )
    .slice(0, SHOWN);
  if (found.length === 0) return null;
  return (
    <CommandGroup heading="Agents">
      {found.map((agent) => (
        <CommandItem
          key={agent.id}
          value={`agent-${agent.id}`}
          onSelect={() => onOpen(agent.id)}
        >
          <AgentFace agent={agent} size={18} />
          <span className="min-w-0 flex-1 truncate">
            <CommandMatch text={agent.name} query={query} />
          </span>
          <CommandShortcut>@{agent.handle}</CommandShortcut>
        </CommandItem>
      ))}
    </CommandGroup>
  );
}
