import { z } from "zod";
import type { BrowserConnectorPrompt } from "@/lib/api/bindings/BrowserConnectorPrompt";
import type { PluginConnector } from "@/lib/api/bindings/PluginConnector";
import { invoke } from "@/lib/api/bridge-failure";
import { connectorCallSummarySchema } from "@/lib/api/connector-call";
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
    sign_in: z.enum(["github_cli", "api_key", "browser_or_api_key"]),
    uses_browser: z.boolean(),
    last_used_at: z.string().optional(),
    status: z.enum([
      "disconnected",
      "connected",
      "session_only",
      "sign_in_again",
      "keychain_locked",
      "unavailable",
    ]),
    account: z
      .object({ name: z.string(), details: z.string().nullable() })
      .nullable(),
  }),
);

const browserPromptSchema = lazySchema(() =>
  z.object({ attempt_id: z.uuid(), host: z.string().min(1) }),
);

const connectorsSchema = lazySchema(() => z.array(connectorSchema));

const recentConnectorCallsSchema = z.array(
  z.object({
    id: z.uuid(),
    tool: z.string(),
    started_at: z.string(),
    chat_id: z.string(),
    chat_title: z.string(),
    archived: z.boolean(),
    summary: connectorCallSummarySchema,
  }),
);
export type RecentConnectorCall = z.infer<
  typeof recentConnectorCallsSchema
>[number];

export type { PluginConnector };

export const pluginsClient = {
  async list(): Promise<PluginConnector[]> {
    return connectorsSchema.parse(await invoke("list_plugin_connectors"));
  },
  async recentCalls(
    connectorId: PluginConnector["id"],
  ): Promise<RecentConnectorCall[]> {
    return recentConnectorCallsSchema.parse(
      await invoke("list_recent_connector_calls", { connectorId }),
    );
  },
  async connect(
    connectorId: PluginConnector["id"],
    key: string,
  ): Promise<PluginConnector> {
    return connectorSchema.parse(
      await invoke("connect_plugin_connector", { connectorId, key }),
    );
  },
  async prepareBrowser(
    connectorId: PluginConnector["id"],
  ): Promise<BrowserConnectorPrompt> {
    return browserPromptSchema.parse(
      await invoke("prepare_plugin_connector_browser", { connectorId }),
    );
  },
  async openBrowser(attemptId: string) {
    await invoke("open_plugin_connector_browser", { attemptId });
  },
  async finishBrowser(attemptId: string): Promise<PluginConnector> {
    return connectorSchema.parse(
      await invoke("finish_plugin_connector_browser", { attemptId }),
    );
  },
  async cancelBrowser(attemptId: string): Promise<boolean> {
    return z
      .boolean()
      .parse(await invoke("cancel_plugin_connector_browser", { attemptId }));
  },
  async disconnect(
    connectorId: PluginConnector["id"],
  ): Promise<PluginConnector> {
    return connectorSchema.parse(
      await invoke("disconnect_plugin_connector", { connectorId }),
    );
  },
};
