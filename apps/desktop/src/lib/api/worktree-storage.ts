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
  async openFolder(id: string) {
    await invoke("worktree_storage_open_folder", { id });
  },
};
