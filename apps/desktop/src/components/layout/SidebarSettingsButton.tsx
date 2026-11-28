import { useEffect, type ComponentProps } from "react";
import { Settings } from "lucide-react";
import { IconButton } from "@/components/ui/icon-button";
import { StatusDot } from "@/components/ui/status-dot";
import { refreshDetailedLogging } from "@/features/settings/detailed-logging";
import { useNeeds } from "@/features/settings/use-needs";
import { ariaKeyShortcuts, shortcutLabel } from "@/lib/shortcuts";

export function SidebarSettingsButton({
  current,
  onClick,
}: {
  current: boolean;
  onClick: ComponentProps<typeof IconButton>["onClick"];
}) {
  useEffect(() => {
    void refreshDetailedLogging();
  }, []);
  const notices = useNeeds().flatMap((need) => {
    switch (need.kind) {
      case "command-line":
        return ["Command needs setup"];
      case "agent-skills":
        return ["Skills need setup"];
      case "update":
      case "logging":
        return [need.mark];
      default:
        return [];
    }
  });
  const description = notices.join(" · ");
  return (
    <IconButton
      id="sidebar-settings"
      label="Settings"
      tooltipLabel={description ? `Settings · ${description}` : "Settings"}
      shortcut={shortcutLabel("go-settings")}
      aria-keyshortcuts={ariaKeyShortcuts("go-settings")}
      aria-current={current ? "page" : undefined}
      aria-description={description || undefined}
      onClick={onClick}
    >
      <Settings aria-hidden="true" />
      {!!description && (
        <StatusDot
          className="sidebar-settings-dot"
          tone={description === "Update ready" ? "unread" : "attention"}
          size={6}
        />
      )}
    </IconButton>
  );
}
