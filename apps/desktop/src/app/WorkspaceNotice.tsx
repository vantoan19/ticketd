import type { ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { WorkspaceNoticeContext } from "@/lib/workspace-notice-context";
import { useWorkspaceState } from "@/lib/workspace-state";

/** A reserved header control reports the failure before it is safe to move the pane. */
export function WorkspaceNotice({
  label,
  children,
}: {
  label: string;
  children: ReactNode;
}) {
  // A write failure opens a little further from the header and the window edge.
  const failing = useWorkspaceState() !== null;
  return (
    <Popover>
      <PopoverTrigger asChild>
        <IconButton
          label={label}
          size="icon-compact"
          variant="attention"
          data-workspace-notice=""
        >
          <DesktopIcon name="TriangleAlert" size="inherit" />
        </IconButton>
      </PopoverTrigger>
      <PopoverContent
        align="end"
        alignOffset={-2}
        {...(failing && { sideOffset: 6 })}
        aria-label="Workspace notice"
        variant="workspace"
      >
        <WorkspaceNoticeContext value={true}>{children}</WorkspaceNoticeContext>
      </PopoverContent>
    </Popover>
  );
}
