import { listen } from "@tauri-apps/api/event";
import { invoke, toFailure } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import { z } from "zod";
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
const workspaceUpgradeSchema = lazySchema(() =>
  z.discriminatedUnion("state", [
    z.object({ revision: z.number(), state: z.literal("idle") }),
    z.object({ revision: z.number(), state: z.literal("needs_upgrade") }),
    z.object({ revision: z.number(), state: z.literal("preparing_backup") }),
    z.object({
      revision: z.number(),
      state: z.literal("backing_up"),
      /** Whole percent of the backup done, 0 to 100. */
      percent: z.number().int().min(0).max(100),
    }),
    z.object({ revision: z.number(), state: z.literal("upgrading") }),
    z.object({ revision: z.number(), state: z.literal("waiting") }),
    z.object({ revision: z.number(), state: z.literal("done") }),
    z.object({
      revision: z.number(),
      state: z.literal("failed"),
      failure: z
        .object({ code: z.string(), message: z.string() })
        .transform(toFailure),
      backup_path: z.string().nullable(),
    }),
  ]),
);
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
