import { AttachmentSettings } from "@/features/settings/AttachmentSettings";
import { sectionMeta } from "@/features/settings/settings-sections";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";

import { WorktreeStorage } from "./WorktreeStorage";

/** Settings › Storage: local worktrees, Chat folders and attachment storage. */
export function FilesPage() {
  return (
    <SettingsPage {...sectionMeta("files")}>
      <WorktreeStorage />
      <AttachmentSettings />
    </SettingsPage>
  );
}
