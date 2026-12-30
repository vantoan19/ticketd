import { useCallback, useState } from "react";
import { lazyView } from "@/app/lazy-view";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { Popover, PopoverTrigger } from "@/components/ui/popover";
import { StatusDot } from "@/components/ui/status-dot";
import { useIsMobile } from "@/hooks/use-mobile";
import { useVisited } from "@/hooks/use-visited";
import {
  useSyncStatusSummary,
  type SyncStatusSummary,
} from "./sync-status-summary";
import "./sync-status-trigger.css";

const LazySyncStatusPopoverContent = lazyView(() =>
  import("./SyncStatusPopoverContent").then(
    (module) => module.SyncStatusPopoverContent,
  ),
);

export function SidebarSyncStatus() {
  const [open, setOpen] = useState(false);
  const opened = useVisited(open);
  const [openSummary, setOpenSummary] = useState<SyncStatusSummary | null>(
    null,
  );
  const narrow = useIsMobile();
  const closedSummary = useSyncStatusSummary();
  const summary = open && openSummary ? openSummary : closedSummary;
  const preload = useCallback(() => {
    void LazySyncStatusPopoverContent.preload({ speculative: true }).catch(
      () => {},
    );
  }, []);
  const handleSummary = useCallback((next: SyncStatusSummary | null) => {
    setOpenSummary((prev) => {
      if (prev === next) return prev;
      if (
        prev &&
        next &&
        prev.label === next.label &&
        prev.tone === next.tone &&
        prev.busy === next.busy
      )
        return prev;
      return next;
    });
  }, []);
  const close = useCallback(() => setOpen(false), []);
  return (
    <Popover open={open} onOpenChange={setOpen} modal={narrow}>
      <PopoverTrigger asChild>
        <IconButton
          data-sync-status-trigger=""
          data-sidebar-dismiss="false"
          size="icon-compact"
          label={`Sync status: ${summary.label}`}
          onPointerEnter={preload}
          onFocus={preload}
        >
          <span
            className="sync-status-glyph"
            data-spinning={summary.busy || undefined}
          >
            <DesktopIcon name="RefreshCw" />
          </span>
          <StatusDot tone={summary.tone} size={6} />
        </IconButton>
      </PopoverTrigger>
      {opened && (
        <LazySyncStatusPopoverContent
          narrow={narrow}
          onClose={close}
          onSummary={handleSummary}
        />
      )}
    </Popover>
  );
}
