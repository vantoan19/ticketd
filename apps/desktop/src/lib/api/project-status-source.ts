import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";

export const projectStatusSourceSchema = lazySchema(() =>
  z.enum(["workspace", "private", "built_in"]),
);
export type ProjectStatusSource = z.infer<typeof projectStatusSourceSchema>;

const previewSchema = lazySchema(() => {
  const count = z.number().int().nonnegative();
  return z.object({
    project_id: z.string(),
    from: projectStatusSourceSchema,
    to: projectStatusSourceSchema,
    affected_tickets: count,
    affected_trashed_tickets: count,
    remapped_tickets: count,
    automations: count,
    automation_names: z.array(z.string()),
    fingerprint: z.string(),
    samples: z.array(
      z.object({ reference: z.string(), from: z.string(), to: z.string() }),
    ),
  });
});
export type ProjectStatusSourcePreview = z.infer<typeof previewSchema>;

// The core owns Undo history. Keep all receipt data intact for the round trip.
const changeSchema = lazySchema(() =>
  z.looseObject({ preview: previewSchema, receipt: z.string().min(1) }),
);
export type ProjectStatusSourceChange = z.infer<typeof changeSchema>;

const outcomeSchema = lazySchema(() =>
  z.discriminatedUnion("result", [
    z.object({ result: z.literal("applied"), value: changeSchema }),
    z.object({ result: z.literal("changed"), value: previewSchema }),
  ]),
);

export const projectStatusSourceClient = {
  preview: async (projectId: string, source: ProjectStatusSource) =>
    previewSchema.parse(
      await invoke("preview_project_status_source", { projectId, source }),
    ),
  change: async (
    projectId: string,
    source: ProjectStatusSource,
    preview: ProjectStatusSourcePreview,
  ) =>
    outcomeSchema.parse(
      await invoke("change_project_status_source", {
        projectId,
        source,
        preview,
      }),
    ),
  undo: async (change: ProjectStatusSourceChange) => {
    z.nullish(z.never()).parse(
      await invoke("undo_project_status_source", { change }),
    );
  },
};
