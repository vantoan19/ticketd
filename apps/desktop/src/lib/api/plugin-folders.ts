import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { z } from "zod";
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
export type PluginProgram = z.infer<typeof pluginProgramSchema>;

const folderSchema = lazySchema(() =>
  z.object({
    name: z.string(),
    display_name: z.string(),
    publisher: z.string().nullable(),
    version: z.string().nullable(),
    warnings: z.array(z.string()),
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
            kind: z.enum(["read", "send", "change", "delete"]).optional(),
            now: z.string().optional(),
          }),
        ),
        tickets: z.object({ id: z.string(), place: z.string() }).nullable(),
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
      .record(z.string(), z.object({ id: z.string(), name: z.string() }))
      .optional(),
    origin: z.string(),
    revision: z.string(),
    development: z.boolean().default(false),
    changes_pending: z.boolean().default(false),
    removal_pending: z.boolean().default(false),
  }),
);
const previewSchema = lazySchema(() =>
  z.object({
    folder: folderSchema,
    origin: z.string(),
    id: z.string(),
    revision: z.string().optional(),
  }),
);

const updateSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    revision: z.string().optional(),
    changes: z.object({
      changed_files: z.int().nonnegative(),
      servers: z.array(
        z.object({
          name: z.string(),
          new_tools: z.array(z.string()),
          changed_tools: z.array(z.string()),
          removed_tools: z.array(z.string()),
          added_hosts: z.array(z.string()),
          removed_hosts: z.array(z.string()),
          command: z
            .object({
              before: pluginProgramSchema.nullable(),
              after: pluginProgramSchema.nullable(),
            })
            .nullable(),
        }),
      ),
    }),
  }),
);

export type PluginUpdateReview = z.infer<typeof updateSchema>;
export type PluginFolder = z.infer<typeof folderSchema>;
export type PluginFolderServer = PluginFolder["servers"][number];
export type InstalledPlugin = z.infer<typeof installedSchema>;
export type PluginFolderPreview = z.infer<typeof previewSchema>;

const removalSchema = lazySchema(() =>
  z.object({
    name: z.string(),
    approval: z.string(),
    agents: z.array(z.object({ id: z.string(), name: z.string() })),
    tickets: z.number().int().nonnegative(),
  }),
);

export type PluginRemoval = z.infer<typeof removalSchema>;

export const pluginFoldersClient = {
  choose() {
    return open({
      directory: true,
      multiple: false,
      title: "Choose a plugin folder",
    });
  },
  async list() {
    return z.array(installedSchema).parse(await invoke("list_plugin_folders"));
  },
  async prepare(folder: string) {
    return previewSchema.parse(
      await invoke("plugin_folder_prepare", { folder }),
    );
  },
  async prepareUpdate(name: string) {
    return updateSchema.parse(
      await invoke("plugin_folder_prepare_update", { name }),
    );
  },
  async develop(name: string, enabled: boolean) {
    return installedSchema.parse(
      await invoke("plugin_folder_develop", { name, enabled }),
    );
  },
  async approve(id: string) {
    return installedSchema.parse(await invoke("plugin_folder_approve", { id }));
  },
  async previewRemoval(name: string) {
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
