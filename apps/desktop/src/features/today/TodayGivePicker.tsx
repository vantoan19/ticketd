import { useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { AgentFace } from "@/features/agents/AgentFace";
import { ticketRead, useRead } from "@/lib/workspace-reads";
import type { GiveChoice } from "./use-today-recipients";

export function TodayGiveMenu({
  reference,
  expanded,
  title,
  choices,
  disabled,
  onChoose,
}: {
  reference: string | null | undefined;
  expanded?: boolean;
  title: string;
  choices: GiveChoice[] | undefined;
  disabled: boolean;
  onChoose: (choice: GiveChoice) => void;
}) {
  const [open, setOpen] = useState(false);
  const ticket = useRead(ticketRead, reference ?? "", {
    active: open && Boolean(reference),
  });
  const readingTicket = Boolean(reference && !ticket.value && !ticket.failure);
  const assigned = ticket.value?.assigned_agent;
  const preferred = choices?.find(
    ({ to }) => to.kind === "agent" && to.id === assigned?.id,
  );
  const available = choices?.filter((choice) => choice !== preferred);
  const groups = [
    { name: "Assigned Agent", items: preferred ? [preferred] : [] },
    { name: "Free now", items: available?.filter(({ busy }) => !busy) ?? [] },
    {
      name: "Busy, can take more",
      items: available?.filter(({ busy }) => busy) ?? [],
    },
  ];
  return (
    <DropdownMenu open={open} onOpenChange={setOpen}>
      <DropdownMenuTrigger asChild>
        <Button
          type="button"
          size="sm"
          variant={expanded ? "outline" : "ghost"}
          aria-label={`Give ${title} to an agent`}
          disabled={disabled}
        >
          Give to agent <DesktopIcon name="ChevronDown" size={14} />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        {!readingTicket &&
          groups
            .filter(({ items }) => items.length > 0)
            .map(({ name, items }, index) => (
              <div key={name}>
                {index > 0 && <DropdownMenuSeparator />}
                <DropdownMenuLabel>{name}</DropdownMenuLabel>
                {items.map((choice) => (
                  <DropdownMenuItem
                    key={`${choice.to.kind}:${choice.to.id}`}
                    onSelect={() => onChoose(choice)}
                  >
                    {choice.avatar !== undefined ? (
                      <AgentFace
                        agent={{ id: choice.to.id, avatar: choice.avatar }}
                        size={18}
                      />
                    ) : (
                      <DesktopIcon name="Bot" />
                    )}
                    {choice.name}
                  </DropdownMenuItem>
                ))}
              </div>
            ))}
        {assigned && !preferred && (
          <DropdownMenuItem disabled inset>
            {assigned.name} is unavailable
          </DropdownMenuItem>
        )}
        {(readingTicket || !choices?.length) && (
          <DropdownMenuItem disabled inset>
            {choices && !readingTicket
              ? "No Chat apps are available"
              : "Reading agents…"}
          </DropdownMenuItem>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
