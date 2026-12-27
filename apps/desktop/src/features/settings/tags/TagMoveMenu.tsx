import { useRef } from "react";
import { Ellipsis, Layers, Pencil, Tag } from "@/features/settings/icons";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import type {
  TicketTagGroup,
  TicketTagVocabulary,
} from "@/lib/api/ticket-tag-groups";
import type { TicketTagMoveDestination } from "@/lib/api/ticket-tag-moves";

export function TagMoveMenu({
  tag,
  groups,
  disabled,
  onEdit,
  onMove,
}: {
  tag: TicketTagVocabulary["tags"][number];
  groups: TicketTagGroup[];
  disabled: boolean;
  onEdit: (opener: HTMLButtonElement | null) => void;
  onMove: (
    destination: TicketTagMoveDestination,
    name: string,
    opener: HTMLButtonElement | null,
  ) => void;
}) {
  const trigger = useRef<HTMLButtonElement>(null);
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <IconButton
          ref={trigger}
          label={`${tag.name} actions`}
          size="icon-row-action"
        >
          <Ellipsis aria-hidden />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent
        align="end"
        onClick={(event) => event.stopPropagation()}
      >
        <DropdownMenuItem onSelect={() => onEdit(trigger.current)}>
          <Pencil aria-hidden="true" />
          Edit…
        </DropdownMenuItem>
        <DropdownMenuSeparator />
        <DropdownMenuLabel>Move to</DropdownMenuLabel>
        <DropdownMenuRadioGroup
          value={tag.group_id ?? ""}
          onValueChange={(id) => {
            if (disabled || id === (tag.group_id ?? "")) return;
            if (!id) {
              onMove({ kind: "other_tags" }, "Other tags", trigger.current);
              return;
            }
            const group = groups.find((group) => group.id === id);
            if (group)
              onMove({ kind: "group", id }, group.name, trigger.current);
          }}
        >
          {groups.map((group) => (
            <DropdownMenuRadioItem
              key={group.id}
              value={group.id}
              disabled={disabled}
            >
              <Layers aria-hidden="true" />
              {group.name}
            </DropdownMenuRadioItem>
          ))}
          <DropdownMenuRadioItem value="" disabled={disabled}>
            <Tag aria-hidden="true" />
            Other tags
          </DropdownMenuRadioItem>
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
