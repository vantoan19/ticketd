import { useEffect, type ComponentProps } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { StatusDot } from "@/components/ui/status-dot";
import { refreshDetailedLogging } from "@/features/settings/detailed-logging";
import { useNeeds } from "@/features/settings/use-needs";
import { ariaKeyShortcuts, shortcutLabel } from "@/lib/shortcuts";

export function SidebarSettingsButton({
  current,
  onClick,
  onPreload,
}: {
  current: boolean;
  onClick: ComponentProps<typeof IconButton>["onClick"];
  onPreload?: (() => void) | undefined;
}) {
  useEffect(() => {
    void refreshDetailedLogging();
  }, []);
  const notices = useNeeds().flatMap((need) => {
    switch (need.kind) {
      case "command-line":
        return [{ label: "Command needs setup", announce: true }];
      case "agent-skills":
        return [{ label: "Skills need setup", announce: true }];
      case "logging":
        return [{ label: need.mark, announce: true }];
      case "update":
        // The reminder moves here after dismissal from the update status line.
        return [{ label: need.mark, announce: false }];
      default:
        return [];
    }
  });
  const description = notices.map(({ label }) => label).join(" · ");
  return (
    <>
      <IconButton
        id="sidebar-settings"
        label="Settings"
        tooltipLabel={description ? `Settings · ${description}` : "Settings"}
        shortcut={shortcutLabel("go-settings")}
        aria-keyshortcuts={ariaKeyShortcuts("go-settings")}
        aria-current={current ? "page" : undefined}
        aria-description={description || undefined}
        onClick={onClick}
        onPointerEnter={onPreload}
        onFocus={onPreload}
      >
        <DesktopIcon name="Settings" />
        {!!description && (
          <StatusDot
            tone={description === "Update ready" ? "unread" : "attention"}
            size={6}
          />
        )}
      </IconButton>
      <span
        role="status"
        aria-atomic="false"
        aria-relevant="additions"
        className="sr-only"
      >
        {notices.map(({ label, announce }) =>
          announce ? <span key={label}>{label}.</span> : null,
        )}
      </span>
    </>
  );
}
