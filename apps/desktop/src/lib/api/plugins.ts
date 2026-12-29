import { z } from "zod";
import type { BrowserConnectorPrompt } from "@/lib/api/bindings/BrowserConnectorPrompt";
import type { PluginConnector as ConnectorBinding } from "@/lib/api/bindings/PluginConnector";
import { invoke } from "@/lib/api/bridge-failure";
import { connectorCallSummarySchema } from "@/lib/api/connector-call";
import { lazySchema } from "@/lib/api/lazy-schema";
import { pluginSignInChoiceSchema, type PluginSignInChoice } from "./sources";
import {
  pluginProgramSchema,
  signInFieldSchema,
  type PluginProgram,
} from "@/lib/api/plugin-folders";

const linearSourcesSchema = lazySchema(() =>
  z.array(
    z.object({
      id: z.string(),
      name: z.string(),
      account: z.string(),
      revision: z.string(),
    }),
  ),
);
export type LinearSourceChoice = z.infer<typeof linearSourcesSchema>[number];
export type PluginConnector = Omit<ConnectorBinding, "id"> & {
  id: string;
  linear_sources?: LinearSourceChoice[];
  plugin_name?: string | undefined;
  program?: PluginProgram | null | undefined;
  program_stopped?: boolean | undefined;
  server_name?: string | undefined;
  refresh_pending?: boolean | undefined;
  refresh_failure?: { code: string; message: string } | null | undefined;
  plugin_changes_pending?: boolean | undefined;
  plugin_display_name?: string | undefined;
  sign_in_fields?: z.infer<typeof signInFieldSchema>[] | undefined;
};

const connectorSchema = lazySchema(() =>
  z
    .object({
      id: z.union([
        z.enum(["github", "linear", "notion", "atlassian", "development"]),
        z.string().regex(/^plugin:[^:]+:.+$/),
      ]),
      plugin_name: z.string().optional(),
      program: pluginProgramSchema.nullish(),
      program_stopped: z.boolean().optional(),
      server_name: z.string().optional(),
      refresh_pending: z.boolean().optional(),
      refresh_failure: z
        .object({ code: z.string(), message: z.string() })
        .nullish(),
      plugin_changes_pending: z.boolean().optional(),
      plugin_display_name: z.string().optional(),
      sign_in_fields: z.array(signInFieldSchema).optional(),
      name: z.string(),
      description: z.string(),
      host: z.string().nullable(),
      opens: z.string(),
      reads: z.string(),
      asks: z.string(),
      sign_in: z.enum([
        "github_cli",
        "api_key",
        "browser_or_api_key",
        "browser",
        "none_required",
      ]),
      uses_browser: z.boolean(),
      last_used_at: z.string().nullish(),
      linear_sources: linearSourcesSchema.optional(),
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
    })
    .transform(
      ({ last_used_at, linear_sources, ...connector }): PluginConnector => ({
        ...connector,
        ...(last_used_at != null && { last_used_at }),
        ...(linear_sources !== undefined && { linear_sources }),
      }),
    ),
);

const browserPromptSchema = lazySchema(() =>
  z.object({ attempt_id: z.uuid(), host: z.string().min(1) }),
);

const connectorsSchema = lazySchema(() => z.array(connectorSchema));

const toolSettingsSchema = lazySchema(() =>
  z.array(
    z.object({
      connector: z.string(),
      tool: z.string(),
      kind: z.enum(["read", "send", "change", "delete"]),
      revision: z.uuid(),
      description: z.string(),
      choice: z.enum(["allow", "ask", "block"]),
      review: z.enum(["new", "changed"]).nullable(),
      always_at: z.string().nullable(),
    }),
  ),
);

export type ConnectorToolSetting = z.infer<typeof toolSettingsSchema>[number];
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

export const pluginsClient = {
  async retryFolderConnector(connectorId: string) {
    await invoke("retry_program_connector", { connectorId });
  },
  async tools(connectorId: PluginConnector["id"]) {
    return toolSettingsSchema.parse(
      await invoke("list_connector_tool_settings", { connectorId }),
    );
  },
  async chooseTools(
    connectorId: PluginConnector["id"],
    kind: ConnectorToolSetting["kind"],
    choice: ConnectorToolSetting["choice"],
    setting?: ConnectorToolSetting,
  ) {
    const tool = setting
      ? {
          connector: setting.connector,
          tool: setting.tool,
          kind: setting.kind,
          revision: setting.revision,
        }
      : null;
    return toolSettingsSchema.parse(
      await invoke("choose_connector_tool_settings", {
        connectorId,
        kind,
        tool,
        choice,
      }),
    );
  },
  async list(): Promise<PluginConnector[]> {
    return connectorsSchema.parse(await invoke("list_plugin_connectors"));
  },
  async shareLinearSourceSignIn(
    source: LinearSourceChoice,
  ): Promise<PluginConnector> {
    return connectorSchema.parse(
      await invoke("share_linear_source_sign_in", {
        sourceId: source.id,
        revision: source.revision,
      }),
    );
  },
  async programSourceSignIns(
    connectorId: string,
  ): Promise<PluginSignInChoice[]> {
    return z
      .array(pluginSignInChoiceSchema)
      .parse(await invoke("list_program_source_sign_ins", { connectorId }));
  },
  async shareProgramSourceSignIn(
    connectorId: string,
    source: PluginSignInChoice,
  ) {
    return connectorSchema.parse(
      await invoke("share_program_source_sign_in", {
        connectorId,
        sourceId: source.id,
        revision: source.revision,
        approval: source.approval,
      }),
    );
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
  async connectFolder(connectorId: string, values: Record<string, string>) {
    return connectorSchema.parse(
      await invoke("connect_folder_connector", { connectorId, values }),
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
