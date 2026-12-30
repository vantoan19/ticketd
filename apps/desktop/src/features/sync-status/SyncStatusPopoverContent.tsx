import { useContext, useEffect } from "react";
import { useAgentChecks } from "@/features/chats/harness-store";
import { useSyncStatus } from "@/features/sync/sync-status";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { useAgentSyncRows } from "./AgentSyncRows";
import { useBackupsSyncRow } from "./BackupsSyncRow";
import { useSourceSyncRows } from "./SourceSyncRows";
import { SyncStatusPopupContent } from "./SyncStatusPopup";
import { describeStatus, type SyncStatusSummary } from "./sync-status-summary";
import { useWorkspaceSyncRow } from "./WorkspaceSyncRow";

export function SyncStatusPopoverContent({
  narrow,
  onClose,
  onSummary,
}: {
  narrow: boolean;
  onClose: () => void;
  onSummary: (summary: SyncStatusSummary | null) => void;
}) {
  const { openSettings } = useSyncStatus();
  const openSettingsPage = useContext(SettingsNavigation);
  const workspaceSync = useWorkspaceSyncRow(true);
  const backups = useBackupsSyncRow(true);
  const sourceRows = useSourceSyncRows();
  const agents = useAgentSyncRows(true);
  const { checks, checkAgain } = useAgentChecks({ readOnShow: false });
  const groups = [
    { id: "workspace", label: "Workspace", rows: [workspaceSync, backups] },
    ...(sourceRows.length
      ? [{ id: "sources", label: "Ticket sources", rows: sourceRows }]
      : []),
    ...(agents.length
      ? [
          {
            id: "agents",
            label: "Agents",
            rows: agents,
            action: {
              label: checks.forcing ? "Refreshing…" : "Force refresh",
              onClick: checkAgain,
              disabled: checks.forcing,
            },
          },
        ]
      : []),
  ];
  const { label, tone, busy } = describeStatus(
    groups.flatMap(({ rows }) => rows),
  );
  useEffect(() => {
    onSummary({ label, tone, busy });
  }, [label, tone, busy, onSummary]);
  useEffect(() => () => onSummary(null), [onSummary]);
  return (
    <SyncStatusPopupContent
      narrow={narrow}
      groups={groups}
      links={[
        { label: "Sync settings", onClick: () => openSettings() },
        {
          label: "Manage connections",
          onClick: () => openSettingsPage?.("ticket-sources"),
        },
      ]}
      onClose={onClose}
    />
  );
}
