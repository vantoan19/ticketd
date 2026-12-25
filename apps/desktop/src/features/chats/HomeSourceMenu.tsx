/** The plus of a new Home Chat: everything a person can bring into it. */
import { useRef, type ReactNode } from "react";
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
  items: (handoff: () => void) => ReactNode;
}) {
  // A choice that opens a popover keeps the menu from taking the focus back,
  // which would close it.
  const handedOff = useRef(false);
  const handoff = () => {
    handedOff.current = true;
  };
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
          if (!handedOff.current) return;
          handedOff.current = false;
          event.preventDefault();
        }}
      >
        {onAttach && (
          <DropdownMenuItem onSelect={onAttach}>Attach files</DropdownMenuItem>
        )}
        {items(handoff)}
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
