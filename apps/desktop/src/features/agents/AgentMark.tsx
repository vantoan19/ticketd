import type { Agent } from "@/features/agents/client";

/** The Agent's own mark, or its initials. */
export function AgentMark({
  agent,
}: {
  agent: Pick<Agent, "avatar" | "name">;
}) {
  const initials = agent.name
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((word) => [...word][0])
    .join("")
    .toUpperCase();
  return (
    <span className="agent-mark" aria-hidden="true">
      {agent.avatar || initials}
    </span>
  );
}
