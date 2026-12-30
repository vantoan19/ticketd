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

export function AgentHomeIntro({ home }: { home: HomeProfile }) {
  return (
    <div className="agent-intro">
      <div className="agent-intro-identity">
        <AgentFace
          agent={{ id: home.agentId, avatar: home.avatar }}
          size={36}
        />
        <h2 id="chat-heading">{home.name}</h2>
      </div>
      {home.description && <p>{home.description}</p>}
    </div>
  );
}

export function AgentHomeStarts({
  disabled,
  onStart,
}: {
  disabled: boolean;
  /** Puts an idea's words in the composer, unsent. */
  onStart: (prompt: string) => void;
}) {
  return (
    <div className="agent-starts" role="group" aria-label="Suggested starts">
      <p>Suggested</p>
      {AGENT_IDEAS.map((idea) => (
        <Button
          key={idea.label}
          type="button"
          variant="ghost-foreground"
          size="suggestion"
          disabled={disabled}
          onClick={() => onStart(idea.prompt)}
        >
          <DesktopIcon name={idea.icon} size={16} data-icon="inline-start" />
          {idea.label}
        </Button>
      ))}
    </div>
  );
}
