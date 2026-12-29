import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";

const connectorSchema = lazySchema(() =>
  z.object({
    id: z.enum(["github", "linear"]),
    name: z.string(),
    description: z.string(),
    host: z.string().nullable(),
    opens: z.string(),
    reads: z.string(),
    asks: z.string(),
    sign_in: z.enum(["github_cli", "api_key"]),
    status: z.enum([
      "disconnected",
      "connected",
      "session_only",
      "sign_in_again",
      "unavailable",
    ]),
    account: z
      .object({ name: z.string(), details: z.string().nullable() })
      .nullable(),
  }),
);

const connectorsSchema = lazySchema(() => z.array(connectorSchema));

export type PluginConnector = z.infer<typeof connectorSchema>;

export const pluginsClient = {
  async list() {
    return connectorsSchema.parse(await invoke("list_plugin_connectors"));
  },
  async connect(connectorId: PluginConnector["id"], key: string) {
    return connectorSchema.parse(
      await invoke("connect_plugin_connector", { connectorId, key }),
    );
  },
  async disconnect(connectorId: PluginConnector["id"]) {
    return connectorSchema.parse(
      await invoke("disconnect_plugin_connector", { connectorId }),
    );
  },
};
