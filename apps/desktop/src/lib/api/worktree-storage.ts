import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";

const rowSchema = lazySchema(() =>
  z.object({
    id: z.uuid(),
    branch: z.string(),
    path: z.string(),
    availability: z.enum(["available", "missing", "moved", "unverified"]),
    project_name: z.string().nullable(),
    project_archived: z.boolean(),
    in_use: z.boolean().nullable(),
  }),
);
const measurementSchema = lazySchema(() =>
  z.object({
    size_bytes: z.number().nonnegative().nullable(),
    size_complete: z.boolean(),
    last_file_edit: z.iso.datetime().nullable(),
    edit_complete: z.boolean(),
  }),
);
const listSchema = lazySchema(() => z.array(rowSchema));
const measurementsSchema = lazySchema(() =>
  z.array(
    z.object({ id: z.uuid(), measurement: measurementSchema.nullable() }),
  ),
);

export type StorageWorktree = z.infer<typeof rowSchema>;
export type StorageMeasurement = z.infer<typeof measurementSchema>;

export const worktreeStorage = {
  async list() {
    return listSchema.parse(await invoke("worktree_storage_list"));
  },
  async measure(ids: string[]) {
    return measurementsSchema.parse(
      await invoke("worktree_storage_measure", { ids }),
    );
  },
  async previewRemoval(id: string) {
    return previewSchema.parse(
      await invoke("worktree_storage_preview_removal", { id }),
    );
  },
  async remove(
    id: string,
    review: string,
    acknowledgeIgnored: boolean,
    closeRunningTerminals = false,
  ) {
    return removalSchema.parse(
      await invoke("worktree_storage_remove", {
        id,
        review,
        acknowledgeIgnored,
        closeRunningTerminals,
      }),
    );
  },
  async openFolder(id: string) {
    await invoke("worktree_storage_open_folder", { id });
  },
};

const runningTerminalOwnerSchema = lazySchema(() =>
  z.discriminatedUnion("kind", [
    z.object({ kind: z.literal("chat"), id: z.string() }),
    z.object({ kind: z.literal("ticket"), id: z.string() }),
    z.object({ kind: z.literal("plan"), id: z.string() }),
  ]),
);
const runningTerminalSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    title: z.string(),
    shell_name: z.string(),
    owner: runningTerminalOwnerSchema,
  }),
);
const previewSchema = lazySchema(() =>
  z.object({
    path: z.string(),
    branch: z.string().nullable(),
    commit: z.string().nullable(),
    size_bytes: z.number().nonnegative().nullable(),
    clean: z.boolean().nullable(),
    ignored_paths: z.array(z.string()),
    related_chats: z.array(z.string()),
    blocker: z
      .enum([
        "active_use",
        "local_changes",
        "unverified",
        "missing",
        "moved",
        "removed",
        "partial_removal",
        "detached_head",
        "git_locked",
        "git_operation",
        "unsupported_submodule",
        "hidden_index_changes",
        "filesystem_boundary",
        "git_unavailable",
      ])
      .nullable(),
    review: z.string().nullable(),
    running_terminals: z.array(runningTerminalSchema).default([]),
  }),
);
const removalSchema = lazySchema(() =>
  z.discriminatedUnion("kind", [
    z.object({ kind: z.literal("removed"), branch: z.string() }),
    z.object({ kind: z.literal("review_again") }),
    z.object({ kind: z.literal("git_refused"), details: z.string() }),
    z.object({ kind: z.literal("partial_removal"), details: z.string() }),
  ]),
);

export type WorktreeRunningTerminal = z.infer<typeof runningTerminalSchema>;
export type WorktreeRemovalPreview = z.infer<typeof previewSchema>;
