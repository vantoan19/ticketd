import { useState } from "react";
import { Button } from "@/components/ui/button";
import {
  ContextMenuSub,
  ContextMenuSubContent,
  ContextMenuSubTrigger,
} from "@/components/ui/context-menu";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useMenuParts } from "@/components/ui/menu-parts";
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
  const { kind, Item, Label, Separator } = useMenuParts();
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
  const rows = (
    <>
      {!readingTicket &&
        groups
          .filter(({ items }) => items.length > 0)
          .map(({ name, items }, index) => (
            <div key={name}>
              {index > 0 && <Separator />}
              <Label>{name}</Label>
              {items.map((choice) => (
                <Item
                  key={`${choice.to.kind}:${choice.to.id}`}
                  disabled={disabled}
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
                </Item>
              ))}
            </div>
          ))}
      {assigned && !preferred && (
        <Item disabled>{assigned.name} is unavailable</Item>
      )}
      {(readingTicket || !choices?.length) && (
        <Item disabled>
          {choices && !readingTicket
            ? "No Chat apps are available"
            : "Reading agents…"}
        </Item>
      )}
    </>
  );
  return kind === "context" ? (
    <ContextMenuSub open={open} onOpenChange={setOpen}>
      <ContextMenuSubTrigger disabled={disabled}>
        Give to agent
      </ContextMenuSubTrigger>
      <ContextMenuSubContent>{rows}</ContextMenuSubContent>
    </ContextMenuSub>
  ) : (
    <DropdownMenu open={open} onOpenChange={setOpen}>
      <DropdownMenuTrigger asChild>
        <Button
          type="button"
          size={expanded ? "sm" : "compact"}
          className={expanded ? undefined : "-mx-1"}
          variant={expanded ? "outline" : "ghost"}
          aria-label={`Give ${title} to an agent`}
          disabled={disabled}
        >
          Give to agent <DesktopIcon name="ChevronDown" size={14} />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">{rows}</DropdownMenuContent>
    </DropdownMenu>
  );
}
