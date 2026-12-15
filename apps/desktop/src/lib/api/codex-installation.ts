import { Channel, invoke } from "@tauri-apps/api/core";
import { z } from "zod";

const installationSchema = z.object({
  recommended_version: z.string().nullable(),
  managed_executable: z.string().nullable(),
});

const stageSchema = z.enum(["downloading", "verifying", "activating"]);

const resultSchema = z.discriminatedUnion("status", [
  z.object({ status: z.literal("installed") }),
  z.object({ status: z.literal("canceled") }),
  z.object({ status: z.literal("failed"), message: z.string() }),
]);

export type CodexInstallationInfo = z.infer<typeof installationSchema>;
export type CodexInstallStage = z.infer<typeof stageSchema>;

export async function codexInstallationInfo() {
  return installationSchema.parse(await invoke("codex_installation"));
}

export async function installCodex(
  onProgress: (stage: CodexInstallStage) => void,
) {
  const progress = new Channel<unknown>();
  progress.onmessage = (payload) => {
    const stage = stageSchema.safeParse(payload);
    if (stage.success) onProgress(stage.data);
  };
  return resultSchema.parse(await invoke("install_codex", { progress }));
}

export async function cancelCodexInstallation() {
  await invoke("cancel_codex_installation");
}
