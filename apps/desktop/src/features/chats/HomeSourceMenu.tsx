/** The plus of an Agent's Home: everything a person can bring into the Chat. */
import { useState, type ReactNode } from "react";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { Plus } from "@/lib/icons";

export function HomeSourceMenu({
  disabled,
  onAttach,
  onContext,
  items,
}: {
  disabled: boolean;
  onAttach?: (() => void) | undefined;
  onContext?: (() => void) | undefined;
  items?: ((handoff: () => void) => ReactNode) | undefined;
}) {
  // A choice that opens a popover keeps the menu from taking the focus back,
  // which would close it.
  const [handedOff, setHandedOff] = useState(false);
  const handoff = () => setHandedOff(true);
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <IconButton
          type="button"
          variant="ghost"
          size="icon-compact"
          label="Attach a source"
          disabled={disabled}
        >
          <Plus aria-hidden />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent
        align="start"
        onCloseAutoFocus={(event) => {
          if (!handedOff) return;
          setHandedOff(false);
          event.preventDefault();
        }}
      >
        {onAttach && (
          <DropdownMenuItem onSelect={onAttach}>Attach files</DropdownMenuItem>
        )}
        {items?.(handoff)}
        {onContext && (
          <DropdownMenuItem
            onSelect={() => {
              handoff();
              onContext();
            }}
          >
            What this message sends
          </DropdownMenuItem>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
