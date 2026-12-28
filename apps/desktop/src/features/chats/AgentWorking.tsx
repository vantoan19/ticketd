/** The line above a discussion's box while its Agent answers. */
import { Spinner } from "@/components/ui/spinner";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { AgentFace } from "@/features/agents/AgentFace";
import { useAgentProfile } from "@/features/chats/agent-chat-context";
import "./agent-chat.css";

export function AgentWorking({
  agent,
  onStop,
}: {
  agent: { id: string; name: string };
  onStop: (() => void) | undefined;
}) {
  const profile = useAgentProfile(agent);
  return (
    <div className="agent-working">
      <AgentFace agent={profile} size={20} />
      <span role="status">{profile.name} is working</span>
      {profile.handle && (
        <span className="agent-working-handle">@{profile.handle}</span>
      )}
      <Spinner size={16} />
      {onStop && (
        <Button type="button" variant="ghost" size="control" onClick={onStop}>
          <DesktopIcon name="Square" size={12} />
          Stop
        </Button>
      )}
    </div>
  );
}
