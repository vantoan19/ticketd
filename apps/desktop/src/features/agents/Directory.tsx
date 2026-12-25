import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { Agent } from "@/features/agents/client";
import { AgentFace } from "@/features/agents/AgentFace";
import type { OpenAgents } from "@/features/agents/route";

/** Every saved Agent, each a press away from its Chat. */
export function Directory({
  agents,
  go,
}: {
  agents: readonly Agent[];
  go: OpenAgents;
}) {
  return (
    <section className="agent-page" aria-label="Agents">
      <header className="agent-bar">
        <DesktopIcon name="Bot" />
        <strong>Agents</strong>
        <div className="agent-bar-actions">
          <Button
            variant="ghost"
            size="sm"
            onClick={() => go({ page: "requests" })}
          >
            <DesktopIcon name="Inbox" data-icon="inline-start" />
            Requests
          </Button>
          <Button size="sm" onClick={() => go({ page: "new" })}>
            <DesktopIcon name="Plus" data-icon="inline-start" />
            New Agent
          </Button>
        </div>
      </header>
      <div className="agent-scroll">
        <div className="agent-ledger">
          <h1>Personal Agents</h1>
          <ul aria-label="Personal Agents">
            {agents.map((agent) => (
              <li key={agent.id}>
                <button
                  type="button"
                  onClick={() => go({ page: "home", agentId: agent.id })}
                >
                  <AgentFace agent={agent} />
                  <strong>{agent.name}</strong>
                  <small>@{agent.handle}</small>
                </button>
              </li>
            ))}
          </ul>
        </div>
      </div>
    </section>
  );
}
