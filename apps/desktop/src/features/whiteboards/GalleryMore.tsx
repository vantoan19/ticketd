import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { useRead } from "@/lib/workspace-reads";
import { trashRead } from "./api";
import "./trash.css";

/** The gallery's ⋯: Whiteboards' Trash, with what is in it. */
export function GalleryMore({ onTrash }: { onTrash: () => void }) {
  const count = useRead(trashRead, null).value?.length;
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <IconButton label="More">
          <DesktopIcon name="MoreHorizontal" />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-64">
        <DropdownMenuItem onSelect={onTrash}>
          <DesktopIcon name="Trash2" size={14} />
          <span className="wb-menu-name">Trash</span>
          {Boolean(count) && <small className="wb-menu-count">{count}</small>}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
