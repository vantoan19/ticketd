import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { connectorDirectoryRead } from "@/features/settings/plugins/connector-reads";
import { useRead } from "@/lib/workspace-reads";

/** From the Linear source to the same service in Plugins, where agents get it. */
export function LinearAgentsSection({ onOpen }: { onOpen: () => void }) {
  const { value: connectors } = useRead(connectorDirectoryRead, null);
  const linear = connectors?.find(({ id }) => id === "linear");
  // Once agents have a sign-in it can be another one, with other choices.
  const offered = !linear || linear.status === "disconnected";
  return (
    <SettingsSection title="Agents">
      <SettingsList>
        <SettingsRow
          leading={
            <span className="mx-1.5 text-(--icon-foreground)">
              <DesktopIcon name="Plug" size={18} />
            </span>
          }
          title="Agents can use Linear too"
          description={
            offered
              ? "With this same sign-in. They ask before they change anything."
              : "Choose what they can do in Plugins."
          }
          onOpen={onOpen}
          openControl={
            <Button type="button" variant="ghost" size="sm" onClick={onOpen}>
              Plugins
              <DesktopIcon name="ChevronRight" size={14} tone="muted" />
            </Button>
          }
        />
      </SettingsList>
    </SettingsSection>
  );
}
