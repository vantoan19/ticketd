import { listen } from "@tauri-apps/api/event";
import { invoke } from "@/lib/api/bridge-failure";
import { g, type Infer } from "@/lib/wire-guard";

const updateInfo = g.object({
  version: g.string(),
  release_url: g.url(),
  upgrades_workspace: g.boolean(),
});

const snapshot = g.intersection(
  g.object({
    revision: g.number().int().nonnegative(),
    automatic: g.boolean(),
    dismissed: g.boolean(),
    install_on_quit: g.boolean(),
  }),
  g.discriminatedUnion("status", [
    g.object({ status: g.literal("unavailable") }),
    g.object({ status: g.literal("idle") }),
    g.object({ status: g.literal("checking") }),
    g.object({ status: g.literal("up_to_date"), checked_at: g.number() }),
    g.object({ status: g.literal("check_failed") }),
    g.object({
      status: g.literal("downloading"),
      update: updateInfo,
      percent: g.number().int().min(0).max(100).nullable(),
      manual: g.boolean(),
    }),
    g.object({
      status: g.literal("download_failed"),
      update: updateInfo,
      error: g.string(),
      verification_failed: g.boolean(),
    }),
    g.object({ status: g.literal("manual_install"), update: updateInfo }),
    g.object({ status: g.literal("ready"), update: updateInfo }),
    g.object({ status: g.literal("closing_chats"), update: updateInfo }),
    g.object({ status: g.literal("installing"), update: updateInfo }),
  ]),
);

const runningWork = g.object({
  chats: g.number().int().nonnegative(),
  runs: g.number().int().nonnegative(),
});

export type UpdateInfo = Infer<typeof updateInfo>;
export type UpdateSnapshot = Infer<typeof snapshot>;
export type RunningWork = Infer<typeof runningWork>;

export const updateClient = {
  async state() {
    return snapshot.parse(await invoke("updates_state"));
  },
  listen(changed: (state: UpdateSnapshot) => void) {
    return listen("ticketd://update-state", ({ payload }) => {
      const state = snapshot.safeParse(payload);
      if (state.success) changed(state.data);
    });
  },
  async setAutomatic(enabled: boolean) {
    return snapshot.parse(await invoke("updates_set_automatic", { enabled }));
  },
  check: () => invoke<void>("updates_check"),
  dismiss: (version: string) => invoke<void>("updates_dismiss", { version }),
  async restartDetails(version: string) {
    return runningWork.parse(
      await invoke("updates_restart_details", { version }),
    );
  },
  install: (version: string) => invoke<void>("updates_install", { version }),
};
