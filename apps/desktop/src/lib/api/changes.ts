import { invoke } from "@/lib/api/bridge-failure";
import { g } from "@/lib/wire-guard";

const tokenSchema = g.number().int();

export const changesClient = {
  /** A number that moves whenever any workspace data changes, from any writer. */
  async token(): Promise<number> {
    return tokenSchema.parse(await invoke("workspace_change_token"));
  },
};
