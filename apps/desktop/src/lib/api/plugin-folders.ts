import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { z } from "zod";
import type { InstalledPluginView } from "@/lib/api/bindings/InstalledPluginView";
import type { PluginFolder as WirePluginFolder } from "@/lib/api/bindings/PluginFolder";
import type { PluginFolderReview } from "@/lib/api/bindings/PluginFolderReview";
import type { PluginRemoval as WirePluginRemoval } from "@/lib/api/bindings/PluginRemoval";
import type { PluginUpdateReview as WirePluginUpdateReview } from "@/lib/api/bindings/PluginUpdateReview";
import type { ProgramPreview } from "@/lib/api/bindings/ProgramPreview";
import type { ValidatedWire } from "@/lib/api/validated-wire";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";

export const signInFieldSchema = lazySchema(() =>
  z.object({
    key: z.string(),
    title: z.string(),
    help: z.string().nullable(),
    secret: z.boolean(),
  }),
);

export const pluginProgramSchema = lazySchema(() =>
  z.object({
    command: z.string(),
    args: z.array(z.string()),
    cwd: z.string().nullable(),
    downloads_code: z.boolean(),
  }),
);
export type PluginProgram = ValidatedWire<
  typeof pluginProgramSchema,
  ProgramPreview
>;

const identitySchema = lazySchema(() =>
  z.object({
    display_name: z.string(),
    publisher: z.string().nullable(),
    version: z.string().nullable(),
  }),
);
export type PluginIdentity = z.output<typeof identitySchema>;

const itemNameSchema = lazySchema(() =>
  z.object({ one: z.string(), many: z.string() }),
);

/** Data URLs of a PNG or SVG, ready for an image element. In a folder's `logo` they are file paths. */
const logoSchema = lazySchema(() =>
  z.object({ light: z.string(), dark: z.string().nullable() }),
);
export type PluginLogo = z.output<typeof logoSchema>;

/** The plugin's images. A server without its own logo uses the plugin's. */
const logosSchema = lazySchema(() =>
  z.object({
    plugin: logoSchema.nullable(),
    servers: z.record(z.string(), logoSchema),
  }),
);
export type PluginLogos = z.output<typeof logosSchema>;

const folderSchema = lazySchema(() =>
  identitySchema.extend({
    name: z.string(),
    description: z.string().optional(),
    warnings: z.array(z.string()),
    logo: logoSchema.optional(),
    servers: z.array(
      z.object({
        name: z.string(),
        type: z.enum(["stdio", "streamable-http"]),
        hosts: z.array(z.string()),
        sign_in: z.array(z.string()),
        sign_in_fields: z.array(signInFieldSchema),
        tools: z.record(
          z.string(),
          z.object({
            kind: z
              .string()
              .pipe(z.enum(["read", "send", "change", "delete"]))
              .optional(),
            now: z.string().optional(),
          }),
        ),
        tickets: z
          .object({
            id: z.string(),
            place: z.string(),
            items: itemNameSchema.optional(),
          })
          .nullable(),
        logo: logoSchema.optional(),
        address: z.string().nullable(),
        program: pluginProgramSchema.nullable(),
      }),
    ),
  }),
);

const installedSchema = lazySchema(() =>
  z.object({
    folder: folderSchema,
    connectors: z
      .record(
        z.string(),
        z.object({
          id: z.string(),
          name: z.string(),
          /** The connector's own logo, else the plugin's. */
          logo: logoSchema.nullable().optional(),
        }),
      )
      .optional(),
    logos: logosSchema.optional(),
    origin: z.string(),
    revision: z.string(),
    approval_id: z.string().min(1),
    bundle: z.boolean().optional(),
    development: z.boolean().default(false),
    changes_pending: z.boolean().default(false),
    /** When ticketd stopped the plugin because its files had changed. */
    changed_at: z.string().optional(),
    removal_pending: z.boolean().default(false),
    name_reserved: z.boolean().optional(),
  }),
);
const changesSchema = lazySchema(() =>
  z.object({
    previous: identitySchema.optional(),
    changed_files: z.int().nonnegative(),
    logo_changed: z.boolean().optional(),
    servers: z.array(
      z.object({
        name: z.string(),
        logo_changed: z.boolean().optional(),
        items: z
          .object({
            before: itemNameSchema.nullable(),
            after: itemNameSchema.nullable(),
          })
          .optional(),
        new_tools: z.array(z.string()),
        changed_tools: z.array(z.string()),
        removed_tools: z.array(z.string()),
        added_hosts: z.array(z.string()),
        removed_hosts: z.array(z.string()),
        reconnect: z.boolean().optional(),
        command: z
          .object({
            before: pluginProgramSchema.nullable(),
            after: pluginProgramSchema.nullable(),
          })
          .nullable(),
      }),
    ),
  }),
);

const previewSchema = lazySchema(() =>
  z.object({
    folder: folderSchema,
    logos: logosSchema.optional(),
    origin: z.string(),
    bundle: z.boolean().optional(),
    update: changesSchema.optional(),
    id: z.string(),
    revision: z.string().optional(),
    approval_id: z.string().min(1),
  }),
);

const updateSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    revision: z.string().optional(),
    approval_id: z.string().min(1),
    changes: changesSchema,
    folder: folderSchema,
    logos: logosSchema.optional(),
  }),
);

export type PluginUpdateReview = ValidatedWire<
  typeof updateSchema,
  WirePluginUpdateReview
>;
export type PluginFolder = ValidatedWire<typeof folderSchema, WirePluginFolder>;
export type PluginFolderServer = PluginFolder["servers"][number];
export type InstalledPlugin = ValidatedWire<
  typeof installedSchema,
  InstalledPluginView
>;
export type PluginFolderPreview = ValidatedWire<
  typeof previewSchema,
  PluginFolderReview
>;

const removalSchema = lazySchema(() =>
  z.object({
    name: z.string(),
    approval: z.string(),
    agents: z.array(z.object({ id: z.string(), name: z.string() })),
    tickets: z.number().int().nonnegative(),
  }),
);

export type PluginRemoval = ValidatedWire<
  typeof removalSchema,
  WirePluginRemoval
>;

export const pluginFoldersClient = {
  choose(source: "bundle" | "folder") {
    if (source === "bundle")
      return open({
        directory: false,
        multiple: false,
        title: "Choose a plugin bundle",
        filters: [
          { name: "Plugin bundles", extensions: ["ticketd-plugin", "zip"] },
        ],
      });
    return open({
      directory: true,
      multiple: false,
      title: "Choose a plugin folder",
    });
  },
  async list(): Promise<InstalledPlugin[]> {
    return z.array(installedSchema).parse(await invoke("list_plugin_folders"));
  },
  async prepare(folder: string): Promise<PluginFolderPreview> {
    return previewSchema.parse(
      await invoke("plugin_folder_prepare", { folder }),
    );
  },
  async prepareUpdate(name: string): Promise<PluginUpdateReview> {
    return updateSchema.parse(
      await invoke("plugin_folder_prepare_update", { name }),
    );
  },
  async develop(name: string, enabled: boolean): Promise<InstalledPlugin> {
    return installedSchema.parse(
      await invoke("plugin_folder_develop", { name, enabled }),
    );
  },
  async approve({
    id,
    approval_id,
  }: Pick<
    PluginFolderPreview,
    "id" | "approval_id"
  >): Promise<InstalledPlugin> {
    try {
      return installedSchema.parse(
        await invoke("plugin_folder_approve", { id }),
      );
    } catch (reason) {
      // Identical content can share a revision across approvals. Native approval
      // can succeed with changes pending, but never with removal pending.
      const installed = await pluginFoldersClient.list().catch(() => []);
      const applied = installed.find(
        (plugin) =>
          plugin.approval_id === approval_id && !plugin.removal_pending,
      );
      if (applied) return applied;
      void pluginFoldersClient.cancel(id).catch(() => undefined);
      throw reason;
    }
  },
  async previewRemoval(name: string): Promise<PluginRemoval> {
    return removalSchema.parse(
      await invoke("plugin_folder_preview_removal", { name }),
    );
  },
  async remove(confirmation: PluginRemoval) {
    await invoke("plugin_folder_remove", { confirmation });
  },
  async cancel(id: string) {
    await invoke("plugin_folder_cancel", { id });
  },
  async listen(
    onRequest: (folder: string) => void,
    onFailure: (reason: unknown) => void,
    signal: AbortSignal,
  ) {
    if (!("__TAURI_INTERNALS__" in window)) return () => {};
    // A notification can arrive before the listener is installed. Drain the
    // queue on startup and serialize subsequent drains with that first one.
    let pending = Promise.resolve();
    function take() {
      pending = pending.then(async () => {
        try {
          while (!signal.aborted) {
            const folder = z
              .string()
              .nullable()
              .parse(await invoke("take_plugin_folder_request"));
            if (signal.aborted || !folder) break;
            onRequest(folder);
          }
        } catch (reason) {
          if (!signal.aborted) onFailure(reason);
        }
      });
    }
    const unlisten = await listen("plugin-folder-request", take);
    take();
    return unlisten;
  },
};
