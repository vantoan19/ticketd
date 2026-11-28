import { useRef } from "react";
import { Check, Ellipsis } from "lucide-react";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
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
  onMove,
}: {
  tag: TicketTagVocabulary["tags"][number];
  groups: TicketTagGroup[];
  disabled: boolean;
  onMove: (
    destination: TicketTagMoveDestination,
    name: string,
    opener: HTMLButtonElement | null,
  ) => void;
}) {
  const trigger = useRef<HTMLButtonElement>(null);
  if (!groups.length) return null;
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <IconButton
          ref={trigger}
          label={`Move ${tag.name}`}
          disabled={disabled}
        >
          <Ellipsis aria-hidden />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent
        align="end"
        onClick={(event) => event.stopPropagation()}
      >
        <DropdownMenuLabel>Move to</DropdownMenuLabel>
        {groups.map((group) => (
          <DropdownMenuItem
            key={group.id}
            disabled={tag.group_id === group.id}
            aria-current={tag.group_id === group.id || undefined}
            onSelect={() =>
              onMove(
                { kind: "group", id: group.id },
                group.name,
                trigger.current,
              )
            }
          >
            {group.name}
            {tag.group_id === group.id && (
              <Check className="ml-auto" aria-hidden />
            )}
          </DropdownMenuItem>
        ))}
        <DropdownMenuItem
          disabled={tag.group_id === null}
          aria-current={tag.group_id === null || undefined}
          onSelect={() =>
            onMove({ kind: "other_tags" }, "Other tags", trigger.current)
          }
        >
          Other tags
          {tag.group_id === null && <Check className="ml-auto" aria-hidden />}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
