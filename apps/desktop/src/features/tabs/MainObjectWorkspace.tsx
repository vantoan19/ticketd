import type { RefObject } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { StatusDot } from "@/components/ui/status-dot";
import { shortcutLabel } from "@/lib/shortcuts";
import "./main-object-layout.css";

export {
  MainObjectDetailsPopover,
  MainObjectDetailsSection,
} from "./MainObjectDetailsPopover";

/**
 * Shared header tail (`Details` + `Tabs`) placed immediately after `⋯` in
 * Ticket and Plan headers, matching Design v4 and Chat's header controls.
 */
export function MainObjectHeaderControls({
  detailsLabel = "",
  detailsOpen = false,
  detailsDocked = false,
  detailsId,
  detailsToggleRef,
  detailsAttention = false,
  onToggleDetails,
  tabsOpen,
  tabsRunningTerminal = false,
  onToggleTabs,
}: {
  /** Without `onToggleDetails` only the Tabs toggle renders (a ticket has no Details column). */
  detailsLabel?: string | undefined;
  detailsOpen?: boolean | undefined;
  detailsDocked?: boolean | undefined;
  detailsId?: string | undefined;
  detailsToggleRef?: RefObject<HTMLButtonElement | null> | undefined;
  detailsAttention?: boolean | undefined;
  onToggleDetails?: (() => void) | undefined;
  tabsOpen: boolean;
  tabsRunningTerminal?: boolean | undefined;
  onToggleTabs: () => void;
}) {
  return (
    <>
      {onToggleDetails && (
        <IconButton
          ref={detailsToggleRef}
          type="button"
          data-details-toggle=""
          data-badged=""
          variant="ghost"
          size="icon-compact"
          label="Details"
          tooltipLabel={
            detailsOpen ? `Hide ${detailsLabel}` : `Show ${detailsLabel}`
          }
          aria-pressed={detailsOpen}
          aria-expanded={detailsOpen}
          aria-haspopup={detailsDocked ? "dialog" : undefined}
          aria-controls={detailsOpen ? detailsId : undefined}
          onClick={onToggleDetails}
        >
          <DesktopIcon name="List" />
          {detailsAttention && <StatusDot tone="attention" size={6} />}
        </IconButton>
      )}
      <IconButton
        type="button"
        data-tabs-toggle=""
        data-badged=""
        variant="ghost"
        size="icon-compact"
        label="Tabs"
        tooltipLabel={tabsOpen ? "Hide Tabs" : "Show Tabs"}
        shortcut={shortcutLabel("tabs-open-terminal")}
        aria-pressed={tabsOpen}
        aria-expanded={tabsOpen}
        onClick={onToggleTabs}
      >
        <DesktopIcon name="PanelRight" />
        {tabsRunningTerminal && <StatusDot tone="monitoring" size={6} />}
      </IconButton>
    </>
  );
}
