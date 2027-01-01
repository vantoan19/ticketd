import { z } from "zod";
import { g } from "@/lib/wire-guard";
import type { BrowserConnectorPrompt as WireBrowserPrompt } from "@/lib/api/bindings/BrowserConnectorPrompt";
import type { ConnectorDirectoryEntry } from "@/lib/api/bindings/ConnectorDirectoryEntry";
import type { ConnectorToolSetting as WireToolSetting } from "@/lib/api/bindings/ConnectorToolSetting";
import type { ConnectorView } from "@/lib/api/bindings/ConnectorView";
import type { FolderConnectResult as WireFolderConnectResult } from "@/lib/api/bindings/FolderConnectResult";
import type { FolderConnectorStatus } from "@/lib/api/bindings/FolderConnectorStatus";
import type { FolderConnectorView } from "@/lib/api/bindings/FolderConnectorView";
import type { LinearSourceChoice as WireLinearSourceChoice } from "@/lib/api/bindings/LinearSourceChoice";
import type { PluginConnector as WirePluginConnector } from "@/lib/api/bindings/PluginConnector";
import { pluginConnectorIds } from "@/lib/api/bindings/PluginConnectorId";
import type { RecentConnectorCall as WireRecentCall } from "@/lib/api/bindings/RecentConnectorCall";
import type { ValidatedWire } from "@/lib/api/validated-wire";
import { invoke } from "@/lib/api/bridge-failure";
import { connectorCallSummarySchema } from "@/lib/api/connector-call";
import { lazySchema } from "@/lib/api/lazy-schema";
import { pluginSignInChoiceSchema, type PluginSignInChoice } from "./sources";
import {
  pluginProgramSchema,
  signInFieldSchema,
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
export type LinearSourceChoice = ValidatedWire<
  typeof linearSourcesSchema,
  WireLinearSourceChoice[]
>[number];

export const connectorSchema = lazySchema(() =>
  z
    .object({
      id: z.union([
        z.enum(pluginConnectorIds),
        z.string().regex(/^plugin:[^:]+:.+$/),
      ]),
      plugin_name: z.string().optional(),
      program: pluginProgramSchema.nullish(),
      program_stopped: z.boolean().optional(),
      /** The last line a stopped program printed before it exited. */
      program_last_message: z.string().optional(),
      server_name: z.string().optional(),
      refresh_pending: z.boolean().optional(),
      refresh_checking: z.boolean().optional(),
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
      signed_in_at: z.string().optional(),
      sign_in_ended_at: z.string().optional(),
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
    } satisfies Record<
      keyof (WirePluginConnector &
        FolderConnectorStatus &
        ConnectorDirectoryEntry),
      z.ZodType
    >)
    .transform(({ last_used_at, linear_sources, ...connector }) => ({
      ...connector,
      ...(last_used_at != null && { last_used_at }),
      ...(linear_sources !== undefined && { linear_sources }),
    })),
);

export type PluginConnector = ValidatedWire<
  typeof connectorSchema,
  ConnectorDirectoryEntry
>;
type BuiltInConnector = ValidatedWire<
  typeof connectorSchema,
  WirePluginConnector
>;
type FolderConnector = ValidatedWire<
  typeof connectorSchema,
  FolderConnectorView
>;
type ConnectorResult = ValidatedWire<typeof connectorSchema, ConnectorView>;

const browserPromptSchema = lazySchema(() =>
  z.object({ attempt_id: z.uuid(), host: z.string().min(1) }),
);

type BrowserConnectorPrompt = ValidatedWire<
  typeof browserPromptSchema,
  WireBrowserPrompt
>;
export const folderConnectSchema = lazySchema(() =>
  z.union([browserPromptSchema, connectorSchema]),
);
type FolderConnectResult = ValidatedWire<
  typeof folderConnectSchema,
  WireFolderConnectResult
>;

const connectorsSchema = lazySchema(() => z.array(connectorSchema));

const toolKindSchema = lazySchema(() =>
  z.enum(["read", "send", "change", "delete"]),
);

const toolSettingsSchema = lazySchema(() =>
  z.array(
    z.object({
      connector: z.string(),
      tool: z.string(),
      kind: toolKindSchema,
      revision: z.uuid(),
      description: z.string(),
      choice: z.enum(["allow", "ask", "block"]),
      review: z
        .string()
        .nullable()
        .pipe(z.enum(["new", "changed"]).nullable()),
      always_at: z.string().nullable(),
      service_changed: z.boolean(),
    }),
  ),
);

export type ConnectorToolSetting = ValidatedWire<
  typeof toolSettingsSchema,
  WireToolSetting[]
>[number];
const recentConnectorCallsSchema = z.array(
  z.object({
    id: z.uuid(),
    tool: z.string(),
    kind: toolKindSchema,
    started_at: z.string(),
    chat_id: z.string(),
    chat_title: z.string(),
    archived: z.boolean(),
    harness: z.string(),
    summary: connectorCallSummarySchema,
  }),
);
export type RecentConnectorCall = ValidatedWire<
  typeof recentConnectorCallsSchema,
  WireRecentCall[]
>[number];

export const pluginsClient = {
  async retryFolderConnector(connectorId: string) {
    await invoke("retry_program_connector", { connectorId });
  },
  async tools(
    connectorId: PluginConnector["id"],
  ): Promise<ConnectorToolSetting[]> {
    return toolSettingsSchema.parse(
      await invoke("list_connector_tool_settings", { connectorId }),
    );
  },
  async chooseTools(
    connectorId: PluginConnector["id"],
    kind: ConnectorToolSetting["kind"],
    choice: ConnectorToolSetting["choice"],
    setting?: ConnectorToolSetting,
  ): Promise<ConnectorToolSetting[]> {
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
  ): Promise<BuiltInConnector> {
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
    return g
      .array(pluginSignInChoiceSchema)
      .parse(await invoke("list_program_source_sign_ins", { connectorId }));
  },
  async shareProgramSourceSignIn(
    connectorId: string,
    source: PluginSignInChoice,
  ): Promise<FolderConnector> {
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
  ): Promise<BuiltInConnector> {
    return connectorSchema.parse(
      await invoke("connect_plugin_connector", { connectorId, key }),
    );
  },
  async connectFolder(
    connectorId: string,
    values: Record<string, string>,
  ): Promise<FolderConnectResult> {
    return folderConnectSchema.parse(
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
  async finishBrowser(attemptId: string): Promise<ConnectorResult> {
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
  ): Promise<ConnectorResult> {
    return connectorSchema.parse(
      await invoke("disconnect_plugin_connector", { connectorId }),
    );
  },
};
