import { invoke } from "@/lib/api/bridge-failure";
import { g } from "@/lib/wire-guard";

/** Reads the active workspace's stable ID for device-local storage keys. */
export async function readWorkspaceId(): Promise<string> {
  return g
    .string()
    .min(1)
    .parse(await invoke("attachment_workspace_id"));
}
