/** Who the next message is for, in the composer of a Chat that has an Agent. */
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { AgentFace } from "@/features/agents/AgentFace";
import { useAgentProfile } from "@/features/chats/agent-chat-context";
import type { AgentChoice } from "@/features/chats/recipient";
import "./agent-chat.css";

export function AgentRecipientPicker({
  recipient,
  chosen,
  choices,
  elsewhere,
  elsewhereRefused,
  disabled,
  onPick,
  onAttach,
}: {
  recipient: AgentChoice;
  /** The person picked this Agent, so the pick can be taken back. */
  chosen: boolean;
  choices: readonly AgentChoice[] | undefined;
  elsewhere?: readonly (AgentChoice & { reason: string })[] | undefined;
  /** A queued message is being edited, which cannot move to a new Chat. */
  elsewhereRefused: boolean;
  disabled: boolean;
  onPick: (agent: AgentChoice | null) => void;
  /** Set where the composer draws no attach button of its own. */
  onAttach?: () => void;
}) {
  const profile = useAgentProfile(recipient);
  const handle = profile.handle ?? recipient.handle;
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          type="button"
          variant="ghost-foreground"
          size="control"
          className="max-w-2/5 min-w-0 shrink-0"
          disabled={disabled}
          aria-label={`Sending to ${profile.name}. Choose an Agent`}
        >
          <AgentFace agent={profile} size={20} />
          <span className="truncate">
            {handle ? `@${handle}` : profile.name}
          </span>
          <DesktopIcon name="ChevronDown" size={14} data-icon="inline-end" />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" className="max-w-80">
        {choices?.map((agent) => (
          <DropdownMenuItem key={agent.id} onSelect={() => onPick(agent)}>
            <span className="truncate">{agent.name}</span>
            <span className="truncate text-muted-foreground">
              @{agent.handle}
            </span>
          </DropdownMenuItem>
        ))}
        {elsewhere?.map((agent) => (
          <DropdownMenuItem
            key={agent.id}
            disabled={elsewhereRefused}
            onSelect={() => onPick(agent)}
          >
            <span className="truncate">{agent.name}</span>
            <span className="truncate text-muted-foreground">
              {elsewhereRefused ? agent.reason : "New Chat"}
            </span>
          </DropdownMenuItem>
        ))}
        {chosen && (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuItem onSelect={() => onPick(null)}>
              Stop asking {recipient.name}
            </DropdownMenuItem>
          </>
        )}
        {onAttach && (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuItem onSelect={onAttach}>
              Attach files…
            </DropdownMenuItem>
          </>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
