import { useContext, useState } from "react";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { useSyncStatus } from "@/features/sync/sync-status";
import { useBackupsSyncRow } from "./BackupsSyncRow";
import { useSourceSyncRows } from "./SourceSyncRows";
import { SyncStatusPopup } from "./SyncStatusPopup";
import { useWorkspaceSyncRow } from "./WorkspaceSyncRow";

export function SidebarSyncStatus() {
  const [open, setOpen] = useState(false);
  const { openSettings } = useSyncStatus();
  const openSettingsPage = useContext(SettingsNavigation);
  const workspaceSync = useWorkspaceSyncRow(open);
  const backups = useBackupsSyncRow(open);
  const sourceRows = useSourceSyncRows();
  return (
    <SyncStatusPopup
      onOpenChange={setOpen}
      groups={[
        { id: "workspace", label: "Workspace", rows: [workspaceSync, backups] },
        ...(sourceRows.length
          ? [{ id: "sources", label: "Ticket sources", rows: sourceRows }]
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
