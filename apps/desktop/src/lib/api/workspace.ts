import { invoke } from "@/lib/api/bridge-failure";
import { listen } from "@tauri-apps/api/event";
import { g, type Infer } from "@/lib/wire-guard";
import type { WorkspaceInfo as WireWorkspaceInfo } from "./bindings/WorkspaceInfo";
import type { WorkspaceSummary as WireWorkspaceSummary } from "./bindings/WorkspaceSummary";
import type { ValidatedWire } from "./validated-wire";
import type { BackupInspection, ProjectFavicon } from "./workspace-lazy";

export type { BackupInspection, ProjectFavicon };

const workspaceInfoSchema = g.object({
  path: g.string(),
  tickets: g.number(),
  documents: g.number(),
  projects: g.number(),
  active_plans: g.number(),
  size_bytes: g.number(),
  format_version: g.number(),
});
export type WorkspaceInfo = ValidatedWire<
  typeof workspaceInfoSchema,
  WireWorkspaceInfo
>;

const workspaceSummarySchema = g.object({
  last_change: g.string().nullable(),
  tickets: g.number(),
  documents: g.number(),
  activities: g.number(),
  evidence: g.number(),
  projects: g.number(),
  plans: g.number(),
});
export type WorkspaceSummary = ValidatedWire<
  typeof workspaceSummarySchema,
  WireWorkspaceSummary
>;

const restorePointSchema = g.object({
  path: g.string(),
  kind: g.enum(["daily", "manual", "safety", "pre_migration"]),
  saved_at: g.string(),
  size_bytes: g.number(),
  summary: workspaceSummarySchema.nullable(),
  problem: g.string().nullable(),
  update_version: g.string().optional(),
});
export type RestorePoint = Infer<typeof restorePointSchema>;

const restorePointListSchema = g.object({
  points: g.array(restorePointSchema),
  total_bytes: g.number(),
});
export type RestorePointList = Infer<typeof restorePointListSchema>;

const dailyRestorePointStatusSchema = g.object({
  revision: g.number().int().nonnegative(),
  running: g.boolean(),
  failure: g.object({ code: g.string(), message: g.string() }).nullable(),
});
export type DailyRestorePointStatus = Infer<
  typeof dailyRestorePointStatusSchema
>;

let loadingLazy: Promise<typeof import("./workspace-lazy")> | null = null;
function loadLazy() {
  return (loadingLazy ??= import("./workspace-lazy").catch((err: unknown) => {
    loadingLazy = null;
    throw err;
  }));
}

export const workspaceClient = {
  async info() {
    return workspaceInfoSchema.parse(await invoke("workspace_info"));
  },
  /** Where the workspace file is, read without opening it. */
  async location() {
    return g.string().parse(await invoke("workspace_location"));
  },
  /** Opens a native save dialog; resolves to null when it is cancelled. */
  async chooseSavePath(options: {
    title: string;
    defaultPath: string;
    filterName: string;
    extension: string;
  }) {
    return (await loadLazy()).workspaceLazyClient.chooseSavePath(options);
  },
  /** Opens a native open dialog for one backup file; resolves to null when it is cancelled. */
  async chooseBackupFile(options: { title: string }) {
    return (await loadLazy()).workspaceLazyClient.chooseBackupFile(options);
  },
  /** Opens a native folder picker; resolves to null when it is cancelled. */
  async chooseFolder(options: { title: string }) {
    return (await loadLazy()).workspaceLazyClient.chooseFolder(options);
  },
  /** Checks a backup and summarizes it beside this workspace; changes nothing. */
  async inspectBackup(path: string) {
    return (await loadLazy()).workspaceLazyClient.inspectBackup(path);
  },
  /**
   * The daily restore points and the copies saved before a restore or an update, newest
   * first, and the disk they use.
   */
  async restorePoints() {
    return restorePointListSchema.parse(await invoke("restore_points"));
  },
  async dailyRestorePointStatus() {
    return dailyRestorePointStatusSchema.parse(
      await invoke("daily_restore_point_status"),
    );
  },
  listenDailyRestorePoint(changed: (status: DailyRestorePointStatus) => void) {
    return listen("restore-points-daily-status", ({ payload }) => {
      const status = dailyRestorePointStatusSchema.safeParse(payload);
      if (status.success) changed(status.data);
    });
  },
  /** Back up now: one more restore point, saved at once with no file to choose. */
  async saveRestorePoint() {
    return restorePointSchema.parse(await invoke("save_restore_point"));
  },
  /** Shows the workspace file in the platform file manager. */
  async reveal(path: string) {
    return (await loadLazy()).workspaceLazyClient.reveal(path);
  },
  /** The favicon a Project's folder ships, probed now; null when it has none. */
  async projectIcon(id: string) {
    return (await loadLazy()).workspaceLazyClient.projectIcon(id);
  },
  /** Opens an https link in the default browser. */
  async openLink(url: string) {
    return (await loadLazy()).workspaceLazyClient.openLink(url);
  },
};
