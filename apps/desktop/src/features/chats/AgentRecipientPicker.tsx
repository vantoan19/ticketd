/** Who the next message is for, in the composer of a Chat that has an Agent. */
import { useState, useRef } from "react";
import { composerMenuOffset } from "@/features/chats/composer-overlays";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Tooltip } from "@/components/ui/tooltip";
import { AgentFace } from "@/features/agents/AgentFace";
import { useAgentProfile } from "@/features/chats/agent-chat-context";
import { HandOffMenu } from "@/features/chats/handover/HandoverMenu";
import type { AgentChoice } from "@/features/chats/recipient";
import "./agent-chat.css";

/** One Agent in the menu: face, who it is, and what it is for. */
function AgentRow({ agent, note }: { agent: AgentChoice; note?: string }) {
  const profile = useAgentProfile(agent);
  const about = note ?? profile.description;
  return (
    <>
      <AgentFace agent={profile} />
      <span className="agent-recipient-text">
        <span className="truncate">
          {agent.name} · @{agent.handle}
        </span>
        {about && <small>{about}</small>}
      </span>
    </>
  );
}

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
  const trigger = useRef<HTMLButtonElement>(null);
  const [gap, setGap] = useState(6);
  const handle = profile.handle ?? recipient.handle;
  return (
    <DropdownMenu
      onOpenChange={(open) => {
        if (open) setGap(composerMenuOffset(trigger.current, "top"));
      }}
    >
      <Tooltip content={`Sending to ${profile.name}`}>
        <DropdownMenuTrigger asChild>
          <Button
            ref={trigger}
            type="button"
            data-recipient=""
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
      </Tooltip>
      <DropdownMenuContent
        align="start"
        side="top"
        sideOffset={gap}
        collisionPadding={8}
        className="w-89 min-w-0 max-w-(--radix-dropdown-menu-content-available-width)"
      >
        <DropdownMenuRadioGroup value={recipient.id}>
          {choices?.map((agent) => (
            <DropdownMenuRadioItem
              key={agent.id}
              value={agent.id}
              onSelect={() => onPick(agent)}
            >
              <AgentRow agent={agent} />
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
        {elsewhere?.map((agent) => (
          <DropdownMenuItem
            key={agent.id}
            disabled={elsewhereRefused}
            onSelect={() => onPick(agent)}
          >
            <AgentRow
              agent={agent}
              note={elsewhereRefused ? agent.reason : "New Chat"}
            />
          </DropdownMenuItem>
        ))}
        <HandOffMenu
          parts={{
            Separator: DropdownMenuSeparator,
            Sub: DropdownMenuSub,
            SubTrigger: DropdownMenuSubTrigger,
            SubContent: DropdownMenuSubContent,
            Item: DropdownMenuItem,
          }}
        />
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
