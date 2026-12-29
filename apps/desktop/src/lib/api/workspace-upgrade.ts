import { listen } from "@tauri-apps/api/event";
import { invoke, toFailure } from "@/lib/api/bridge-failure";
import { g } from "@/lib/wire-guard";
import type { UpgradeSnapshot as WireUpgradeSnapshot } from "./bindings/UpgradeSnapshot";
import type { ValidatedWire } from "./validated-wire";

/** The event the desktop emits on every change of the workspace upgrade's state. */
export const workspaceUpgradeEvent = "workspace-upgrade";

/**
 * How opening the workspace stands (`upgrade_progress.rs`). `idle` is a normal launch.
 * `failed` carries the same failure every command reports, so `describeFailure` words it;
 * `backupPath` is set when the upgrade failed after its backup was made, and null when
 * the backup itself failed. `revision` orders states: keep the highest one seen, as the
 * event and `workspaceUpgradeClient.state()` can arrive in either order.
 */
const workspaceUpgradeSchema = g.discriminatedUnion("state", [
  g.object({ revision: g.number(), state: g.literal("idle") }),
  g.object({ revision: g.number(), state: g.literal("needs_upgrade") }),
  g.object({ revision: g.number(), state: g.literal("preparing_backup") }),
  g.object({
    revision: g.number(),
    state: g.literal("backing_up"),
    /** Whole percent of the backup done, 0 to 100. */
    percent: g.number().int().min(0).max(100),
  }),
  g.object({ revision: g.number(), state: g.literal("upgrading") }),
  g.object({ revision: g.number(), state: g.literal("waiting") }),
  g.object({ revision: g.number(), state: g.literal("done") }),
  g.object({
    revision: g.number(),
    state: g.literal("failed"),
    failure: g
      .object({ code: g.string(), message: g.string() })
      .transform(toFailure),
    backup_path: g.string().nullable(),
  }),
]);
export type WorkspaceUpgrade = ValidatedWire<
  typeof workspaceUpgradeSchema,
  WireUpgradeSnapshot
>;

export const workspaceUpgradeClient = {
  /** The current state, for a page that subscribes after the upgrade began. */
  async state() {
    return workspaceUpgradeSchema.parse(
      await invoke("workspace_upgrade_state"),
    );
  },
  listen(changed: (upgrade: WorkspaceUpgrade) => void) {
    return listen(workspaceUpgradeEvent, ({ payload }) => {
      const upgrade = workspaceUpgradeSchema.safeParse(payload);
      if (upgrade.success) changed(upgrade.data);
    });
  },
};
