/** The line above a discussion's box while its Agent answers. */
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
      {profile.handle && <span>@{profile.handle}</span>}
      <span className="agent-working-spin">
        <DesktopIcon name="LoaderCircle" size={16} />
      </span>
      {onStop && (
        <Button type="button" variant="ghost" size="control" onClick={onStop}>
          <DesktopIcon name="Square" size={12} />
          Stop
        </Button>
      )}
    </div>
  );
}
