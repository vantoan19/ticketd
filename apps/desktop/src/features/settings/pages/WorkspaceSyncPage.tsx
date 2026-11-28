import type { SyncProvider } from "@/lib/sync-api";
import { SyncSettings } from "@/features/sync/SyncSettings";
import { sectionMeta } from "@/features/settings/settings-sections";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";

export function WorkspaceSyncPage({
  onReplaced,
  setupProvider,
}: {
  setupProvider?: SyncProvider | undefined;
  /** Called after a download replaced this Workspace. */
  onReplaced: () => Promise<void>;
}) {
  return (
    <SettingsPage {...sectionMeta("workspace-sync")}>
      <SyncSettings onReplaced={onReplaced} setupProvider={setupProvider} />
    </SettingsPage>
  );
}
