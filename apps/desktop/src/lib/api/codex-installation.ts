import { Channel, invoke } from "@tauri-apps/api/core";
import { z } from "zod";

const installationSchema = z.object({
  recommended_version: z.string().nullable(),
  managed_executable: z.string().nullable(),
  named_fallback: z.boolean().default(false),
  update: z.discriminatedUnion("status", [
    z.object({ status: z.literal("available"), version: z.string() }),
    z.object({ status: z.literal("current") }),
    z.object({ status: z.literal("unavailable") }),
  ]),
});

const stageSchema = z.enum(["downloading", "verifying", "activating"]);

const resultSchema = z.discriminatedUnion("status", [
  z.object({ status: z.literal("installed") }),
  z.object({ status: z.literal("canceled") }),
  z.object({ status: z.literal("failed"), message: z.string() }),
]);

export type CodexInstallationInfo = z.infer<typeof installationSchema>;
export type CodexInstallStage = z.infer<typeof stageSchema>;

export async function codexInstallationInfo(installedVersion: string | null) {
  return installationSchema.parse(
    await invoke("codex_installation", { installedVersion }),
  );
}

export async function installCodex(
  operation: "install" | "update",
  onProgress: (stage: CodexInstallStage) => void,
) {
  const progress = new Channel<unknown>();
  progress.onmessage = (payload) => {
    const stage = stageSchema.safeParse(payload);
    if (stage.success) onProgress(stage.data);
  };
  return resultSchema.parse(
    await invoke(operation === "update" ? "update_codex" : "install_codex", {
      progress,
    }),
  );
}

export async function cancelCodexInstallation() {
  await invoke("cancel_codex_installation");
}
