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
    onReviewSave?: (() => void) | undefined;
    /** Absent where there is no other version to compare with. */
    compare?: { on: boolean; run: () => void } | undefined;
  }
>(function DesignMenu(
  { favorite, size, onDetails, onFavorite, onReviewSave, compare },
  ref,
) {
  // These actions take focus themselves, once the menu has let go.
  const afterClose = useRef<(() => void) | null>(null);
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
          const action = afterClose.current;
          if (!action) return;
          afterClose.current = null;
          event.preventDefault();
          action();
        }}
      >
        <DropdownMenuItem onSelect={() => (afterClose.current = onDetails)}>
          <DesktopIcon name="PanelRight" />
          Details
        </DropdownMenuItem>
        <DropdownMenuItem onSelect={onFavorite}>
          <DesktopIcon name="Star" />
          {favorite ? "Remove favorite" : "Add favorite"}
        </DropdownMenuItem>
        {onReviewSave && (
          <DropdownMenuItem
            onSelect={() => (afterClose.current = onReviewSave)}
          >
            <DesktopIcon name="GitMerge" />
            Review competing saves
          </DropdownMenuItem>
        )}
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
