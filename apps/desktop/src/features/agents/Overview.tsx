import { Button } from "@/components/ui/button";
import { AgentIdentity, AgentPage, AgentSwitch } from "./AgentPage";
import type { Agent } from "@/features/agents/client";
import type { OpenAgents } from "@/features/agents/route";

/** One Agent: what it does, what it is working on and how it is set up. */
export function Overview({
  agent,
  agents,
  go,
}: {
  agent: Agent;
  agents: readonly Agent[];
  go: OpenAgents;
}) {
  return (
    <AgentPage
      label={`${agent.name} overview`}
      back={{ label: "Agents", onClick: () => go({ page: "directory" }) }}
      title={
        <AgentSwitch
          label="Overview"
          agents={agents}
          current={agent}
          onSwitch={(next) => go({ page: "overview", agentId: next.id })}
        />
      }
    >
      <AgentIdentity agent={agent} />
      <p>{agent.description}</p>
      <Button onClick={() => go({ page: "home", agentId: agent.id })}>
        Start Chat
      </Button>
    </AgentPage>
  );
}
