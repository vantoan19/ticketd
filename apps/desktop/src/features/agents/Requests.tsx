import { AgentPage } from "./AgentPage";
import type { Agent } from "@/features/agents/client";
import type { AgentRoute, OpenAgents } from "@/features/agents/route";

/** What Agents wait for from the person, and what they finished lately. */
export function Requests({
  go,
}: {
  agents: readonly Agent[];
  route: Extract<AgentRoute, { page: "requests" }>;
  go: OpenAgents;
}) {
  return (
    <AgentPage
      label="Agent requests"
      back={{ label: "Agents", onClick: () => go({ page: "directory" }) }}
      title={<strong>Requests</strong>}
    >
      {null}
    </AgentPage>
  );
}
