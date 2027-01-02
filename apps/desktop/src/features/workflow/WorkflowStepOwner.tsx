import { DesktopIcon } from "@/components/ui/desktop-icon";
import { AgentFace } from "@/features/agents/AgentFace";
import type { StepWho } from "@/lib/api/workflow-contract";
import type { TicketStatus } from "@/lib/statuses";
import type { Agent } from "./use-starts";

export function WorkflowStepOwner({
  kind,
  who,
  holder,
  agents,
  trial = false,
}: {
  kind: TicketStatus;
  who: StepWho | undefined;
  holder?: string | undefined;
  agents: readonly Agent[];
  trial?: boolean;
}) {
  if (kind === "Done" || kind === "Canceled" || kind === "Duplicate")
    return <span className="wf-graph-detail">Ends here</span>;
  const owner = who?.kind ?? "you";
  const id =
    who?.kind === "agent" ? who.agent : owner === "holder" ? holder : undefined;
  const agent = agents.find((one) => one.id === id);
  const starts = who?.kind === "agent" ? who.starts : undefined;
  const named = agent
    ? owner === "holder"
      ? `${agent.name}, who picked it up`
      : agent.name
    : undefined;
  const label =
    named ??
    (owner === "agent"
      ? "Agent unavailable"
      : owner === "holder"
        ? "Whoever has it"
        : owner === "nobody"
          ? "Nobody"
          : "You");
  return (
    <span className="wf-graph-detail">
      {agent ? (
        <AgentFace agent={agent} size={18} />
      ) : (
        <DesktopIcon
          name={
            owner === "agent"
              ? "Bot"
              : owner === "holder"
                ? "Users"
                : owner === "nobody"
                  ? "CirclePause"
                  : "User"
          }
          size={14}
        />
      )}
      <span>{label}</span>
      {starts && agent && !trial && (
        <span className="wf-graph-starts">
          {starts === "by_itself" ? "Automatic" : "Manual"}
        </span>
      )}
      {starts && trial && agent && (
        <span>
          {starts === "by_itself"
            ? "would start by itself"
            : "would wait for Start"}
        </span>
      )}
    </span>
  );
}
