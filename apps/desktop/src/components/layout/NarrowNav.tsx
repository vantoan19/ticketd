import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { ariaKeyShortcuts, shortcutLabel } from "@/lib/shortcuts";
import { SidebarTrigger } from "@/components/ui/sidebar";
import { StatusDot } from "@/components/ui/status-dot";
import { Tooltip } from "@/components/ui/tooltip";
import { useInboxAttention } from "@/features/tickets/use-inbox-attention";

/**
 * The narrow window's way to the navigation sheet: a 32px icon button in the
 * leading slot of the view's own header (DESIGN.md section 5), never a bar of
 * its own. What waits in the sheet shows as a dot on the icon's corner and in
 * the button's name: what needs the person in the Inbox (Chats waiting,
 * agent reviews and reminders, the sidebar's own count) and runs that need
 * them first, then unread Inbox items.
 */
export function NarrowNav({
  onOpenPalette,
  waitingRuns = 0,
  unreadInbox,
}: {
  onOpenPalette: (origin: HTMLButtonElement) => void;
  /** Automation runs that ended needing the person. */
  waitingRuns?: number;
  unreadInbox: number;
}) {
  const needsYou = useInboxAttention()?.needsCount ?? 0;
  const waiting = [
    needsYou > 0 &&
      `${needsYou} ${needsYou === 1 ? "needs" : "need"} you in Inbox`,
    waitingRuns > 0 &&
      `${waitingRuns} ${waitingRuns === 1 ? "run needs" : "runs need"} you`,
  ]
    .filter(Boolean)
    .join(", ");
  const unread = unreadInbox > 0 && `${unreadInbox} unread in Inbox`;
  const name = ["Open navigation", waiting || unread]
    .filter(Boolean)
    .join(", ");
  return (
    <span className="shell-nav">
      <span className="shell-nav-button">
        <Tooltip content="Open navigation" side="bottom">
          <SidebarTrigger
            aria-label={name}
            data-responsive-navigation="navigation"
          >
            <DesktopIcon name="Menu" />
          </SidebarTrigger>
        </Tooltip>
        {(waiting || unread) && (
          <StatusDot size={8} tone={waiting ? "attention" : "unread"} />
        )}
      </span>
      <IconButton
        label="Search"
        data-responsive-navigation="search"
        shortcut={shortcutLabel("command-palette")}
        aria-keyshortcuts={ariaKeyShortcuts("command-palette")}
        onClick={(event) => onOpenPalette(event.currentTarget)}
      >
        <DesktopIcon name="Search" />
      </IconButton>
    </span>
  );
}
