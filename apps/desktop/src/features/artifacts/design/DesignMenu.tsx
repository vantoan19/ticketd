/** What a Design's header keeps behind `…`. */
import { forwardRef, useRef } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";

export const DesignMenu = forwardRef<
  HTMLButtonElement,
  {
    favorite: boolean;
    size?: "icon-compact" | undefined;
    onDetails: () => void;
    onFavorite: () => void;
    /** Absent where there is no other version to compare with. */
    compare?: { on: boolean; run: () => void } | undefined;
  }
>(function DesignMenu({ favorite, size, onDetails, onFavorite, compare }, ref) {
  // Details takes the focus itself, so it opens once the menu has let go.
  const details = useRef(false);
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <IconButton ref={ref} label="More" size={size}>
          <DesktopIcon name="MoreHorizontal" />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent
        align="end"
        onCloseAutoFocus={(event) => {
          if (!details.current) return;
          details.current = false;
          event.preventDefault();
          onDetails();
        }}
      >
        <DropdownMenuItem onSelect={() => (details.current = true)}>
          <DesktopIcon name="PanelRight" />
          Details
        </DropdownMenuItem>
        <DropdownMenuItem onSelect={onFavorite}>
          <DesktopIcon name="Star" />
          {favorite ? "Remove favorite" : "Add favorite"}
        </DropdownMenuItem>
        {compare && (
          <DropdownMenuItem onSelect={compare.run}>
            <DesktopIcon name="Columns2" />
            {compare.on ? "Close comparison" : "Compare"}
          </DropdownMenuItem>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
});
