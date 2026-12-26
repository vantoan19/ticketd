/** Who the person is about to write to, and three ways to start. */
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { AgentFace } from "@/features/agents/AgentFace";
import { AGENT_IDEAS } from "@/features/agents/ideas";
import "./agent-chat.css";

export type HomeProfile = {
  agentId: string;
  name: string;
  handle: string;
  avatar: string;
  description: string;
};

export function AgentHomeIntro({
  home,
  onStart,
}: {
  home: HomeProfile;
  /** Puts an idea's words in the composer, unsent. */
  onStart: (prompt: string) => void;
}) {
  return (
    <div className="agent-intro">
      <AgentFace agent={{ id: home.agentId, avatar: home.avatar }} size={64} />
      <h2 id="chat-heading">{home.name}</h2>
      <small>@{home.handle}</small>
      {home.description && <p>{home.description}</p>}
      <div className="agent-starts">
        {AGENT_IDEAS.map((idea) => (
          <Button
            key={idea.label}
            type="button"
            variant="ghost"
            size="compact"
            onClick={() => onStart(idea.prompt)}
          >
            <DesktopIcon name={idea.icon} size={14} data-icon="inline-start" />
            {idea.label}
          </Button>
        ))}
      </div>
    </div>
  );
}
