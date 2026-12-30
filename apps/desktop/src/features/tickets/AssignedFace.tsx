import { DesktopIcon } from "@/components/ui/desktop-icon";
import { AgentFace } from "@/features/agents/AgentFace";
import type { AssignedAgent } from "@/lib/api/client";
import "./agent-picker.css";

/** The face of an assigned Agent; an outlined gray robot once it is unavailable. */
export function AssignedFace({
  agent,
  size = 18,
}: {
  agent: AssignedAgent;
  size?: 18 | 20;
}) {
  return agent.available ? (
    <AgentFace agent={agent} size={size} />
  ) : (
    <span className="agent-gone" data-size={size} aria-hidden="true">
      <DesktopIcon name="Bot" size="inherit" />
    </span>
  );
}
