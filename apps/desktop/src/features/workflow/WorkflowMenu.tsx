import { useRef } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";

export type WorkflowAction = "add" | "rename" | "copy" | "usage" | "delete";

export function WorkflowMenu({
  name,
  everyday = false,
  canAdd = true,
  project,
  onAction,
}: {
  name: string;
  everyday?: boolean;
  canAdd?: boolean;
  /** One Project's page: says whose tickets are counted, and only adds steps. */
  project?: string;
  onAction: (action: WorkflowAction, button: HTMLButtonElement | null) => void;
}) {
  const trigger = useRef<HTMLButtonElement>(null);
  const handingOff = useRef(false);
  function choose(action: WorkflowAction) {
    handingOff.current = true;
    onAction(action, trigger.current);
  }
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <IconButton ref={trigger} label={`More for ${name}`}>
          <DesktopIcon name="Ellipsis" />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent
        align="end"
        onCloseAutoFocus={(event) => {
          if (handingOff.current) event.preventDefault();
          handingOff.current = false;
        }}
      >
        {project && (
          <DropdownMenuLabel>
            Counts show tickets in {project}.
          </DropdownMenuLabel>
        )}
        {canAdd && (
          <DropdownMenuItem onSelect={() => choose("add")}>
            <DesktopIcon name="Plus" />
            Add a step
          </DropdownMenuItem>
        )}
        {!project && !everyday && (
          <DropdownMenuItem onSelect={() => choose("rename")}>
            <DesktopIcon name="Pencil" />
            Rename…
          </DropdownMenuItem>
        )}
        {!project && (
          <>
            <DropdownMenuItem onSelect={() => choose("copy")}>
              <DesktopIcon name="Copy" />
              New workflow from this one…
            </DropdownMenuItem>
            <DropdownMenuItem onSelect={() => choose("usage")}>
              <DesktopIcon name="Shapes" />
              Who uses this workflow?
            </DropdownMenuItem>
            {!everyday && (
              <>
                <DropdownMenuSeparator />
                <DropdownMenuItem
                  variant="destructive"
                  onSelect={() => choose("delete")}
                >
                  <DesktopIcon name="Trash2" />
                  Delete…
                </DropdownMenuItem>
              </>
            )}
          </>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
