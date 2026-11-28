import { useContext, useState } from "react";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { useSyncStatus } from "@/features/sync/sync-status";
import { useAgentSyncRows } from "./AgentSyncRows";
import { SyncStatusPopup } from "./SyncStatusPopup";
import { useWorkspaceSyncRow } from "./WorkspaceSyncRow";

export function SidebarSyncStatus() {
  const [open, setOpen] = useState(false);
  const { openSettings } = useSyncStatus();
  const openSettingsPage = useContext(SettingsNavigation);
  const workspaceSync = useWorkspaceSyncRow(open);
  const agents = useAgentSyncRows(open);
  return (
    <SyncStatusPopup
      onOpenChange={setOpen}
      groups={[
        { id: "workspace", label: "Workspace", rows: [workspaceSync] },
        ...(agents.length
          ? [{ id: "agents", label: "Agents", rows: agents }]
          : []),
      ]}
      links={[
        { label: "Sync settings", onClick: () => openSettings() },
        {
          label: "Manage connections",
          onClick: () => openSettingsPage?.("ticket-sources"),
        },
      ]}
    />
  );
}
